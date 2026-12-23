# Network Observability

The `network_observability` module provides analysis of network flows captured or supplied to the Stellar-K8s library.
It combines flow storage and statistics with protocol, port, performance, security, anomaly, and topology analysis.
The module is designed to turn pod and service communication records into summaries, alerts, bottleneck reports, and dependency graphs.
Its public types use serialized data structures so callers can expose results through APIs or monitoring integrations.

## Main Types

- `Protocol` identifies a network flow as TCP, UDP, ICMP, or unknown.
- `NetworkFlow` records source and destination addresses, ports, protocol, traffic volume, timing, and Kubernetes pod metadata.
- `FlowStats` summarizes total flows, bytes, packets, average duration, and the largest traffic sources.
- `FlowStore` keeps a bounded in-memory deque of recent flows and supports namespace, pod, and recent-flow queries.
- `ProtocolBreakdown` counts flows and bytes for TCP and UDP, plus counts for ICMP and unknown protocols.
- `PortUsage` reports destination-port activity, byte volume, and an optional well-known service hint.
- `FlowAnalyzer` provides protocol detection and protocol, port, and aggregate flow analysis.
- `AnomalyType` classifies DDoS, port scan, unusual traffic, lateral movement, and data exfiltration findings.
- `AnomalySeverity` ranks findings as critical, high, medium, or low.
- `NetworkAnomaly` describes a detected anomaly, its source, severity, timestamp, and contributing flow count.
- `AnomalyDetector` applies configurable DDoS, port-scan, and data-exfiltration thresholds.
- `LatencyPercentiles` stores minimum, maximum, median, p95, and p99 flow latency values.
- `ThroughputStats` reports total bytes, packets, and estimated throughput in megabits per second.
- `Bottleneck` describes a source-destination pair with above-threshold average latency.
- `PerformanceAnalyzer` computes latency, throughput, and bottleneck measurements.
- `SecurityAlert` describes a policy or lateral-movement security finding.
- `NetworkPolicy` declares allowed ports and namespaces and whether external egress is denied.
- `SecurityMonitor` checks flows against network policies and detects lateral movement.
- `TopologyNode` represents a pod, service, or external destination in a communication graph.
- `TopologyEdge` represents an aggregated connection between two topology nodes.
- `TopologyGraph` stores topology nodes and edges and derives dependencies or isolated nodes.
- `ServiceDependency` summarizes call count, bytes, source, destination, and average latency for a dependency.

## Main Functions

- `FlowStore::new` creates an empty store, while `FlowStore::default` returns the same configuration.
- `FlowStore::add_flow` and `FlowStore::add_flows` insert flows, evicting the oldest entry when the 10,000-flow limit is reached.
- `FlowStore::query_by_namespace` and `FlowStore::query_by_pod` filter stored flows by Kubernetes metadata.
- `FlowStore::query_recent` and `FlowStore::all` return recent or complete flow snapshots.
- `FlowStore::stats` computes aggregate flow statistics from the stored flows.
- `FlowAnalyzer::detect_protocol` infers TCP or UDP from well-known source or destination ports.
- `FlowAnalyzer::service_hint` maps a destination port to a known service name.
- `FlowAnalyzer::protocol_breakdown` groups supplied flows by protocol and byte count.
- `FlowAnalyzer::top_ports` ranks destination ports and adds service hints.
- `FlowAnalyzer::compute_stats` calculates aggregate statistics and top traffic sources for supplied flows.
- `AnomalyDetector::detect_all` runs DDoS, port-scan, and data-exfiltration checks together.
- `AnomalyDetector::detect_ddos`, `AnomalyDetector::detect_port_scan`, and `AnomalyDetector::detect_data_exfiltration` perform individual anomaly checks.
- `PerformanceAnalyzer::compute_latency_percentiles` computes flow-duration percentiles.
- `PerformanceAnalyzer::compute_throughput` estimates traffic throughput over the flow timestamp window.
- `PerformanceAnalyzer::identify_bottlenecks` finds source-destination pairs above a latency threshold.
- `SecurityMonitor::new` builds a monitor with the supplied network policies.
- `SecurityMonitor::check_policy_violations` detects denied external egress and unauthorized ports.
- `SecurityMonitor::detect_lateral_movement` identifies internal sources connected to more than ten internal destinations.
- `SecurityMonitor::generate_security_alerts` combines policy violations and lateral-movement findings.
- `TopologyGraph::build_from_flows` creates nodes and aggregated edges from network flows.
- `TopologyGraph::get_dependencies` returns graph edges connected to a named service.
- `TopologyGraph::find_isolated_nodes` identifies nodes that do not appear in any edge.

## Use in the Operator

The module is available to operator binaries and library consumers through the crate-level `network_observability` module and its public re-exports.
At present, the source search shows no reconciliation loop or operator controller that instantiates `FlowStore`, `AnomalyDetector`, `PerformanceAnalyzer`, `SecurityMonitor`, or `TopologyGraph`.
Those analyzers are therefore available library components, not yet wired into an operator runtime data collection or REST response path.
