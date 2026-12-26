/**
 * WebGL2 validator topology renderer for the Stellar-K8s diagnostics dashboard.
 *
 * The renderer intentionally has no framework dependency: topology updates are
 * uploaded as two compact buffers (nodes and line segments) and drawn in one
 * call per primitive.  This keeps the hot path independent of DOM or layout
 * work and makes a 50-node partition simulation cheap enough for 60 FPS.
 */

'use strict';

const NODE_VERTEX = `#version 300 es
precision highp float;
in vec2 a_position;
in vec3 a_colour;
in float a_health;
uniform float u_time;
out vec3 v_colour;
out float v_health;
void main() {
  float pulse = 1.0 + 0.08 * sin(u_time * 4.0 + a_position.x * 9.0);
  gl_Position = vec4(a_position, 0.0, 1.0);
  gl_PointSize = (8.0 + a_health * 8.0) * pulse;
  v_colour = a_colour;
  v_health = a_health;
}`;

const NODE_FRAGMENT = `#version 300 es
precision highp float;
in vec3 v_colour;
in float v_health;
out vec4 fragColor;
void main() {
  vec2 p = gl_PointCoord * 2.0 - 1.0;
  float d = dot(p, p);
  if (d > 1.0) discard;
  float alpha = 1.0 - smoothstep(0.55, 1.0, d);
  fragColor = vec4(v_colour + v_health * 0.12, alpha);
}`;

const EDGE_VERTEX = `#version 300 es
precision highp float;
in vec2 a_position;
in vec3 a_colour;
out vec3 v_colour;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); v_colour = a_colour; }`;

const EDGE_FRAGMENT = `#version 300 es
precision highp float;
in vec3 v_colour;
out vec4 fragColor;
void main() { fragColor = vec4(v_colour, 0.62); }`;

const STATUS_COLOUR = Object.freeze({
  synced: [0.12, 0.82, 0.38],
  partitioned: [0.94, 0.20, 0.20],
  unknown: [0.92, 0.68, 0.16],
});

function compile(gl, type, source) {
  const shader = gl.createShader(type);
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    const info = gl.getShaderInfoLog(shader);
    gl.deleteShader(shader);
    throw new Error(`Topology shader compile error: ${info}`);
  }
  return shader;
}

function program(gl, vertex, fragment) {
  const result = gl.createProgram();
  const vs = compile(gl, gl.VERTEX_SHADER, vertex);
  const fs = compile(gl, gl.FRAGMENT_SHADER, fragment);
  gl.attachShader(result, vs);
  gl.attachShader(result, fs);
  gl.linkProgram(result);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(result, gl.LINK_STATUS)) {
    throw new Error(`Topology program link error: ${gl.getProgramInfoLog(result)}`);
  }
  return result;
}

function normaliseStatus(status) {
  const value = String(status || 'unknown').toLowerCase();
  if (value === 'synced' || value === 'healthy' || value === 'up') return 'synced';
  if (value === 'partitioned' || value === 'isolated' || value === 'down') return 'partitioned';
  return 'unknown';
}

function clamp(value, min, max) { return Math.max(min, Math.min(max, value)); }

export class ValidatorTopology {
  constructor(canvas, { targetFps = 60 } = {}) {
    this.canvas = canvas;
    this.targetFps = targetFps;
    this.validators = new Map();
    this.links = new Map();
    this.running = false;
    this.dirty = true;
    this._start = performance.now();
    this._raf = null;
    this._init();
    this._resize = new ResizeObserver(() => { this._resizeViewport(); this.dirty = true; });
    this._resize.observe(canvas);
  }

  _init() {
    const gl = this.canvas.getContext('webgl2', { antialias: false, alpha: true });
    if (!gl) throw new Error('WebGL2 is not available in this browser.');
    this.gl = gl;
    this.nodeProgram = program(gl, NODE_VERTEX, NODE_FRAGMENT);
    this.edgeProgram = program(gl, EDGE_VERTEX, EDGE_FRAGMENT);
    this.nodeVao = gl.createVertexArray();
    this.nodeBuffer = gl.createBuffer();
    this.edgeVao = gl.createVertexArray();
    this.edgeBuffer = gl.createBuffer();
    this.nodeCount = 0;
    this.edgeCount = 0;
    this.time = gl.getUniformLocation(this.nodeProgram, 'u_time');
    this._configure(this.nodeVao, this.nodeBuffer, this.nodeProgram, 6);
    this._configure(this.edgeVao, this.edgeBuffer, this.edgeProgram, 5);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    this._resizeViewport();
  }

  _configure(vao, buffer, shader, stride) {
    const gl = this.gl;
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    const position = gl.getAttribLocation(shader, 'a_position');
    const colour = gl.getAttribLocation(shader, 'a_colour');
    gl.enableVertexAttribArray(position);
    gl.vertexAttribPointer(position, 2, gl.FLOAT, false, stride * 4, 0);
    gl.enableVertexAttribArray(colour);
    gl.vertexAttribPointer(colour, 3, gl.FLOAT, false, stride * 4, 2 * 4);
    if (stride === 6) {
      const health = gl.getAttribLocation(shader, 'a_health');
      gl.enableVertexAttribArray(health);
      gl.vertexAttribPointer(health, 1, gl.FLOAT, false, stride * 4, 5 * 4);
    }
    gl.bindVertexArray(null);
  }

  _resizeViewport() {
    const dpr = window.devicePixelRatio || 1;
    const width = Math.max(1, Math.floor(this.canvas.clientWidth * dpr));
    const height = Math.max(1, Math.floor(this.canvas.clientHeight * dpr));
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
      this.gl.viewport(0, 0, width, height);
    }
  }

  _layout() {
    const nodes = [...this.validators.values()].sort((a, b) => a.id.localeCompare(b.id));
    const radius = Math.min(0.78, 0.16 + nodes.length * 0.012);
    nodes.forEach((node, index) => {
      const angle = (index / Math.max(nodes.length, 1)) * Math.PI * 2 - Math.PI / 2;
      node.x = Math.cos(angle) * radius;
      node.y = Math.sin(angle) * radius;
    });
  }

  _upload() {
    this._layout();
    const nodes = [...this.validators.values()];
    const nodeData = new Float32Array(nodes.length * 6);
    nodes.forEach((node, i) => {
      const status = normaliseStatus(node.status);
      const colour = STATUS_COLOUR[status];
      nodeData.set([node.x, node.y, ...colour, clamp(Number(node.health ?? 1), 0, 1)], i * 6);
    });
    const edgeData = [];
    for (const link of this.links.values()) {
      const from = this.validators.get(link.from);
      const to = this.validators.get(link.to);
      // Missing or partitioned endpoints are deliberately omitted: this makes
      // a partition visible in the same frame as its status update.
      if (!from || !to || normaliseStatus(from.status) === 'partitioned' || normaliseStatus(to.status) === 'partitioned') continue;
      edgeData.push(from.x, from.y, 0.10, 0.48, 0.62, to.x, to.y, 0.10, 0.48, 0.62);
    }
    const gl = this.gl;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.nodeBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, nodeData, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.edgeBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(edgeData), gl.DYNAMIC_DRAW);
    this.nodeCount = nodes.length;
    this.edgeCount = edgeData.length / 5;
    this.dirty = false;
  }

  _frame(now) {
    if (!this.running) return;
    if (this.dirty) this._upload();
    const gl = this.gl;
    gl.clearColor(0.02, 0.04, 0.08, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    if (this.edgeCount) {
      gl.useProgram(this.edgeProgram);
      gl.bindVertexArray(this.edgeVao);
      gl.drawArrays(gl.LINES, 0, this.edgeCount);
    }
    if (this.nodeCount) {
      gl.useProgram(this.nodeProgram);
      gl.uniform1f(this.time, (now - this._start) / 1000);
      gl.bindVertexArray(this.nodeVao);
      gl.drawArrays(gl.POINTS, 0, this.nodeCount);
    }
    gl.bindVertexArray(null);
    this._raf = requestAnimationFrame((ts) => this._frame(ts));
  }

  start() { if (!this.running) { this.running = true; this._raf = requestAnimationFrame((ts) => this._frame(ts)); } }
  stop() { this.running = false; if (this._raf !== null) cancelAnimationFrame(this._raf); this._raf = null; }

  updateTopology(snapshot) {
    const validators = Array.isArray(snapshot?.validators) ? snapshot.validators : [];
    const links = Array.isArray(snapshot?.links) ? snapshot.links : [];
    for (const validator of validators) {
      if (!validator || !validator.id) continue;
      this.validators.set(String(validator.id), {
        ...validator,
        id: String(validator.id),
        status: normaliseStatus(validator.status),
      });
    }
    if (links.length) {
      this.links.clear();
      for (const link of links) {
        if (!link?.from || !link?.to) continue;
        const from = String(link.from);
        const to = String(link.to);
        this.links.set(`${from}\u0000${to}`, { from, to });
      }
    }
    this.dirty = true;
  }

  replaceTopology(snapshot) {
    this.validators.clear();
    this.links.clear();
    this.updateTopology(snapshot);
  }

  destroy() { this.stop(); if (this._resize) this._resize.disconnect(); }
}

export { normaliseStatus };
