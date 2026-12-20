# Performance Baselines

This folder stores versioned JSON snapshots of expected Stellar-K8s performance metrics and regression thresholds. These baselines are used to compare benchmark runs and detect performance regressions.

- [`crd-performance-v0.1.0.json`](crd-performance-v0.1.0.json) - Combined v0.1.0 baseline for CRD validation, Helm rendering, Operator API, reconciliation, and regression thresholds.
- [`helm-rendering-v0.1.0.json`](helm-rendering-v0.1.0.json) - Helm rendering baseline with chart, template, throughput, latency, and regression threshold metrics.
- [`operator-api-v0.1.0.json`](operator-api-v0.1.0.json) - Operator API baseline with request, latency, throughput, error-rate, and regression threshold metrics.
- [`v0.1.0.json`](v0.1.0.json) - Initial general operator baseline for traffic, HTTP, reconciliation, API, health-check, CRD, error-rate, and request metrics.
- [`webhook-v0.1.0.json`](webhook-v0.1.0.json) - Initial webhook baseline for validation and mutation latency, throughput, error rate, thresholds, and Go comparison data.
