# Detecting feature state drift

Edge maintains a shared feature cache per environment. Full polling merges the
projects accessible to the refreshing token. Delta polling and streaming apply
events to that cache and maintain separate replay history. The evaluation engine
compiles the cached definitions. After the engine update, the fingerprint covers
all features in the environment and only the segments their strategies reference.
It uses the client API's segment selection without applying a token or name filter.

```prometheus
edge_last_applied_revision_id{environment="production"} 817
edge_feature_state_fingerprint{environment="production"} 3141592653589793
```

Each environment advances independently. Compare replicas with the same upstream,
Edge version and project coverage. For multiple project tokens the revision is
the last applied response's revision. Other projects may still be catching up.
Different token coverage, stale referenced segments from partial refreshes, and different
bootstrap contents can cause lasting differences. Exclude the fallback environment
`*` when multiple unknown cache keys can share it. A snapshot without revision
metadata has only a fingerprint. Separately saved replay cursors may be newer than
the backup and are not used to infer a revision.

## Grafana and Prometheus

These queries assume a scrape label `upstream` identifying a comparable replica
group and a distinct target per node. Substitute your deployment labels or
filter to a single group. Use raw samples without averaging or downsampling.

For a Grafana panel showing any fingerprint disagreement sustained for five
minutes, use this PromQL or MetricsQL expression. The inner comparison returns
zero on agreement, including when only one replica reports.

```promql
min_over_time((
  max by (upstream, environment) (edge_feature_state_fingerprint{environment!="*"})
  != bool
  min by (upstream, environment) (edge_feature_state_fingerprint{environment!="*"})
)[5m:15s]) == 1
```

For a stricter alert, use this instant expression with **for: 5m**. It requires
different fingerprints, equal revisions, and revision data for every fingerprint
target. The `and` inside the count matches identical target label sets.

```promql
(
  max by (upstream, environment) (edge_feature_state_fingerprint{environment!="*"})
  !=
  min by (upstream, environment) (edge_feature_state_fingerprint{environment!="*"})
)
and
(
  max by (upstream, environment) (edge_last_applied_revision_id)
  ==
  min by (upstream, environment) (edge_last_applied_revision_id)
)
and
(
  count by (upstream, environment) (edge_feature_state_fingerprint)
  ==
  count by (upstream, environment) (
    edge_feature_state_fingerprint and edge_last_applied_revision_id
  )
)
```

Use the first query with `edge_last_applied_revision_id` for sustained revision
disagreement. If only revisions differ, cached definitions agree. If both differ,
check propagation delay. Monitor missing targets separately. Range functions can
skip missing samples, so use an alert pending period for continuous evaluation.

## Cost and interpretation

The cache orders features by name and segments by ID when applying updates.
The fingerprint hashes the same JSON records in client response order without
sorting them again. It preserves strategy and variant order. Unreferenced global
segments have no effect. All feature fields count, so even a description
change can cause drift. Envelope version, query, revision and event history are
excluded. Equal fingerprints do not verify engine compilation or client context.
Check `edge_feature_state_warnings_total` for discarded toggles.

The first 52 SHA-256 bits fit exactly in a float64. A random pair can collide
with probability about 1 in 2^52. A numeric gauge avoids creating a new series
on each state change.

For F features, S segments and B serialized bytes, the fingerprint adds an
expected O(F + S + B) pass, plus parameter map ordering. Temporary space covers
referenced segment IDs, the largest serialized record and transient ordered maps.
Initial cache loads now also sort in O(F log F + S log S), as updates already did.
Even one changed flag or an identical replacement incurs a full pass. Refreshes
for one cache key serialize through publication. Hashing holds a shared cache
read guard, which permits reads but can delay writers on the same shard.
One collector locks both gauges together during publication and collection.
Neither requests nor scrapes compute a hash.
