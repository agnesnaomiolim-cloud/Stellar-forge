# Custom Scheduler

The `scheduler` module provides a Kubernetes custom-scheduler implementation for Stellar workloads.
It filters and scores eligible nodes, with special quorum-proximity and latency-aware behavior for validator pods.
Supporting policies add affinity, anti-affinity, topology, cost, resource, taint, and preemption decisions.
The module also supplies metrics, cost estimates, placement simulation, visualization, and Prometheus-backed latency monitoring.

## Main Types

- `Scheduler` runs the custom scheduler loop and binds unscheduled pods to selected nodes.
- `SchedulingConstraint` declares resource, affinity, anti-affinity, topology, cost, or taint requirements.
- `PriorityWeights` controls resource-fit, cost, locality, and balance scoring weights.
- `SchedulingPolicy` combines named constraints, priority weights, and preemption settings.
- `AffinityRule` defines an affinity key, operator, values, and whether it is required.
- `AffinityOperator` provides `In`, `NotIn`, `Exists`, and `DoesNotExist` matching.
- `PodPlacement` describes a pod placed on a node and its labels.
- `AffinityProcessor` filters nodes for affinity and anti-affinity or computes topology skew.
- `NodeResources` represents node capacity, usage, cost, zone, region, labels, and taints.
- `ScoredNode` contains a node score, score breakdown, and feasibility status.
- `MultiObjectiveOptimizer` filters nodes and ranks feasible placements.
- `CostAwareScheduler` estimates placement costs and finds cheap or underutilized nodes.
- `PreemptionCandidate` describes pods that could be evicted to make room for a workload.
- `PreemptionManager` identifies and logs preemption candidates.
- `SchedulingMetrics` tracks scheduling totals, latency percentiles, preemptions, and cost savings.
- `SchedulingMetricsCollector` records scheduling outcomes and recomputes latency metrics.
- `LatencyMonitor` evicts proximity-aware validator pods when quorum latency remains too high.
- `PrometheusClient` queries validator latency averages from Prometheus.
- `WorkloadSpec`, `PlacementDecision`, `SimulationResult`, and `ImpactReport` model scheduling simulations and what-if comparisons.
- `SchedulingSimulator` predicts placements, unschedulable replicas, cost, and utilization.
- `SchedulingVisualizer` renders node-utilization and policy-debug views.

## Main Functions

- `Scheduler::new` creates a scheduler for a Kubernetes client and scheduler name.
- `Scheduler::run` starts the latency monitor and repeated scheduling cycles.
- `SchedulingPolicy::new`, `with_constraint`, `with_weights`, and `stellar_validator` build and configure policies.
- `AffinityProcessor::filter_by_affinity` applies required affinity rules to candidate nodes.
- `AffinityProcessor::filter_by_anti_affinity` excludes nodes already used by matching pods.
- `AffinityProcessor::compute_topology_skew` counts placements across a topology key.
- `MultiObjectiveOptimizer::optimize` filters infeasible nodes and sorts feasible nodes by weighted score.
- `CostAwareScheduler::estimate_placement_cost`, `find_cheapest_viable`, `total_cluster_cost`, and `find_underutilized` calculate cost-placement options.
- `PreemptionManager::find_preemption_candidates` finds low-priority pods that can free enough resources.
- `SchedulingMetricsCollector::record_scheduling_success`, `record_scheduling_failure`, `record_preemption`, and `record_cost_saving` update metrics.
- `LatencyMonitor::run` continuously measures quorum latency and evicts pods above the configured threshold.
- `PrometheusClient::get_validator_latency` retrieves a validator's average latency for a time window.
- `SchedulingSimulator::simulate_placement` predicts replica placements and `what_if_analysis` compares proposed node sets.
- `SchedulingVisualizer::render_node_utilization` and `render_policy_debug` create ASCII diagnostics.

## Use in the Operator

The module is enabled by the operator's `--scheduler` command-line mode.
The operator creates `Scheduler` with the configured scheduler name and runs its loop instead of continuing as the normal reconciliation operator, allowing it to discover unscheduled pods, score nodes, and create pod bindings.
