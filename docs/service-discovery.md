# Service Discovery Module

## Overview

The `service_discovery` module provides automatic service topology discovery and dynamic network orchestration for Stellar infrastructure on Kubernetes. It automatically discovers Stellar Core, Horizon, and Soroban RPC services, maintains a real-time service catalog with health metrics, generates dependency graphs for topology visualization, and enables intelligent routing decisions based on service health and latency characteristics. This enables the operator to build resilient, self-healing networks without manual configuration.

## Core Types and Functions

### Service Registry & Discovery

- **`ServiceRegistry`** — The authoritative registry of all discovered services with async registration, deregistration, and health tracking. Maintains a sliding window of health metrics per service and auto-prunes stale entries.
- **`ServiceRegistration`** — Represents a single registered service endpoint with metadata (name, namespace, service type, version), network information (IP, port), health score, and dependency list.
- **`ServiceEntry`** — A catalog-friendly view of a service derived from its registration, including labels, annotations, and API documentation URLs for external consumers.

### Topology & Dependency Analysis

- **`DependencyGraph`** — Builds a directed acyclic graph of service dependencies from registrations. Provides topological sorting, cycle detection, and export in JSON or Graphviz DOT formats for visualization.
- **`DependencyEdge`** — Represents a directed edge in the dependency graph (e.g., "Horizon depends on Stellar Core").
- **`GraphNode`** — A node in the dependency graph containing service identity, type, namespace, and health score for rendering.
- **`TopologyExport`** — An enum supporting JSON and DOT (Graphviz) export formats for dashboard rendering and documentation generation.

### Health Monitoring

- **`HealthScore`** — A composite health metric (0.0 = dead, 1.0 = perfect) computed from error rate, latency p95, consecutive failures/successes, and threshold-based health state classification (healthy/degraded/unhealthy).
- **`HealthTracker`** — A sliding-window health tracker that records successes/failures and latencies, computes percentile-based metrics, and returns updated `HealthScore` on demand.

### Service Catalog & Routing

- **`ServiceCatalog`** — An in-memory catalog providing a queryable, browsable registry of all discovered services. Supports full-text export to Markdown documentation for API reference generation.
- **`LoadBalancer`** — A routing decision engine supporting health-weighted and round-robin strategies. Selects the best candidate from a list of service replicas based on current health scores.
- **`RoutingDecision`** — The result of a load-balancing selection, including the chosen service and routing metadata.

### Advanced Features

- **`VersionManager`** & **`CanaryConfig`** — Manages canary deployments with configurable traffic split and consistent hashing to minimize mid-flight request failures during version rollouts.
- **`MeshAnnotations`** & **`ServiceMeshIntegration`** — Integration points for Istio and Linkerd service mesh annotations, enabling automatic service mesh policy synthesis.
- **`DiscoveryMetrics`** — Prometheus metrics export for registration/deregistration events, health checks, and routing decisions.

## Module Location

The module is located in `src/service_discovery/` and consists of nine focused submodules:

- `catalog.rs` — Service catalog and API documentation export
- `graph.rs` — Dependency graph construction and topology visualization
- `health.rs` — Health scoring and latency tracking
- `load_balancer.rs` — Routing decision logic
- `mesh.rs` — Service mesh integration (Istio, Linkerd)
- `metrics.rs` — Prometheus metrics export
- `registry.rs` — Core service registry with async RwLock-protected state
- `version.rs` — Canary deployment and version routing
- `mod.rs` — Public API aggregation and re-exports

## Integration in the Operator

The service_discovery module is used by the Stellar-K8s operator to:

1. **Auto-discovery** — Detect Stellar Core, Horizon, and Soroban RPC services as they start and become healthy, without requiring manual service registration.
2. **Health-aware routing** — Route traffic to the healthiest replicas, excluding degraded or unresponsive services.
3. **Dependency mapping** — Build a live topology graph for operator dashboards and troubleshooting runbooks.
4. **Canary deployments** — Coordinate gradual traffic shifts during operator and service node upgrades.
5. **Service mesh integration** — Automatically inject Istio or Linkerd configuration based on service metadata and topology.

The operator consumes this module during the reconciliation loop to maintain a current picture of the cluster's Stellar service topology and health, enabling intelligent scheduling, auto-scaling, and rollout decisions.
