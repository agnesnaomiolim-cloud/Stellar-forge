# Network Gateway

The `gateway` module provides HTTP proxy middleware for Soroban RPC nodes in Stellar-K8s.
It combines per-IP sliding-window rate limiting with CPU-aware throttling and multi-cluster health monitoring.
Circuit breakers isolate unhealthy clusters, while the router distributes reads and writes across the remaining regions.
The health and routing data is designed for a low-lock request hot path and exposes metrics for monitoring.

## Main Types

- `BreakerState` represents a cluster circuit breaker as closed, open, or half-open.
- `CircuitBreakerConfig` sets failure, success, and open-window thresholds.
- `BreakerState_` stores runtime circuit-breaker transitions and counters.
- `ClusterHealth` classifies a cluster as healthy, degraded, desynchronized, or unhealthy.
- `ClusterHealthConfig` defines the RPC endpoint, probe timing, ledger lag, and breaker settings.
- `ClusterHealthEntry` records a cluster's health, breaker state, ledger, latency, and primary status.
- `HealthSnapshot` contains immutable health entries and the highest observed ledger sequence.
- `ClusterHealthMonitor` runs health probes and publishes cluster snapshots.
- `ProbeError` describes failures from a cluster health probe.
- `RpcMethodKind` classifies Soroban JSON-RPC methods as read, write, or unknown.
- `RouterConfig` controls lag limits, degraded fallback, and upstream timeout behavior.
- `RoutingDecision` identifies the selected cluster, endpoint, method kind, and routing reason.
- `RouteReason` explains primary selection, failover, fallback, or no-cluster outcomes.
- `MultiRegionRouter` routes and forwards JSON-RPC requests across monitored clusters.
- `RouterMetrics` and `AtomicRouterMetrics` expose routing counters and lock-free snapshots.
- `ForwardError` reports no-cluster or HTTP forwarding failures.
- `RateLimitConfig` sets CPU-aware base and minimum limits and sliding-window timing.
- `RateLimitDecision` reports allowance, effective limit, remaining capacity, retry, reset, and CPU state.
- `RateLimitEngine` combines per-IP window tracking with CPU-dependent limits.
- `SlidingWindowTracker` tracks bounded request windows for client IP addresses.
- `WindowState` stores timestamps and capacity for one sliding window.

## Main Functions

- `BreakerState::allows_traffic` permits traffic in closed and half-open states.
- `BreakerState_::record_success`, `record_failure`, and `maybe_half_open` advance breaker state.
- `ClusterHealthMonitor::new`, `add_cluster`, and `remove_cluster` initialize and maintain monitored clusters.
- `ClusterHealthMonitor::start` launches one background probe task per cluster.
- `ClusterHealthMonitor::snapshot` and `snapshot_blocking` retrieve the current health snapshot.
- `HealthSnapshot::get`, `read_capable_clusters`, and `write_capable_clusters` query eligible clusters.
- `RpcMethodKind::from_method` and `is_write` classify JSON-RPC methods.
- `MultiRegionRouter::route` and `route_blocking` select a target cluster.
- `MultiRegionRouter::forward` routes and sends a JSON-RPC request upstream.
- `SlidingWindowTracker::try_record` applies a dynamic limit for a client IP.
- `WindowState::try_record`, `count_in_window`, and `retry_after` implement one IP window.
- `RateLimitEngine::check` evaluates a client IP and returns a `RateLimitDecision`.
- `RateLimitEngine::start_background_tasks` refreshes CPU utilization and evicts idle IP state.
- `extract_client_ip` derives a client IP from proxy-forwarding and remote-address values.

## Use in the Operator

The gateway module is exported as `pub mod gateway` from the crate and used directly by the `soroban-gateway-proxy` binary.
The binary registers configured RPC clusters with `ClusterHealthMonitor`, starts its probes, constructs `MultiRegionRouter`, and exposes the proxy through the Axum HTTP endpoints.
