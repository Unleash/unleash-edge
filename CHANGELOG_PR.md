
## [unleash-edge-v20.7.0] - 2026-12-03

### 🚀 Features
- opt-in to fail frontend requests when context enrichment fails (#2093) (by @HenrikBacher) - #2093

### 🐛 Bug Fixes
- pass GitHub token to git-cliff in release PR workflow (#2056) (by @chriswk) - #2056
- bound Prometheus label cardinality driven by request input (#2082) (by @chriswk) - #2082
- bound token cache growth driven by unauthenticated input (#2081) (by @chriswk) - #2081
- token redaction for v2 (#2086) (by @gastonfournier) - #2086
- resolve license enum state correctly (#2106) (by @sighphyre) - #2106

### 💼 Other
- bump taiki-e/install-action from 2.90.3 to 2.90.4 (#2032) (by @dependabot[bot]) - #2032
- bump redis from 1.8.1 to 1.8.2 (#2033) (by @dependabot[bot]) - #2033
- bump taiki-e/install-action from 2.90.4 to 2.90.5 (#2036) (by @dependabot[bot]) - #2036
- bump rand from 0.10.3 to 0.10.4 (#2037) (by @dependabot[bot]) - #2037
- bump launchdarkly-sdk-transport from 0.1.4 to 0.1.5 (#2042) (by @dependabot[bot]) - #2042
- bump eventsource-client from 0.18.1 to 0.18.2 (#2041) (by @dependabot[bot]) - #2041
- bump clap from 4.6.7 to 4.6.8 (#2043) (by @dependabot[bot]) - #2043
- bump taiki-e/install-action from 2.90.5 to 2.90.6 (#2048) (by @dependabot[bot]) - #2048
- bump aws-config from 1.13.2 to 1.13.3 (#2047) (by @dependabot[bot]) - #2047
- bump clap from 4.6.8 to 4.6.9 (#2049) (by @dependabot[bot]) - #2049
- bump regex from 1.13.1 to 1.13.2 (#2050) (by @dependabot[bot]) - #2050
- bump url from 2.5.8 to 2.5.9 (#2057) (by @dependabot[bot]) - #2057
- bump taiki-e/install-action from 2.90.6 to 2.90.8 (#2059) (by @dependabot[bot]) - #2059
- bump ahash from 0.8.12 to 0.8.13 (#2061) (by @dependabot[bot]) - #2061
- bump anyhow from 1.0.104 to 1.0.105 (#2064) (by @dependabot[bot]) - #2064
- bump redis from 1.8.2 to 1.8.3 (#2063) (by @dependabot[bot]) - #2063
- bump anchore/sbom-action/download-syft from 0.24.3 to 0.24.4 (#2062) (by @dependabot[bot]) - #2062
- bump hyper from 1.12.0 to 1.13.0 (#2065) (by @dependabot[bot]) - #2065
- bump aws-config from 1.13.3 to 1.13.4 (#2073) (by @dependabot[bot]) - #2073
- bump taiki-e/install-action from 2.90.8 to 2.90.11 (#2072) (by @dependabot[bot]) - #2072
- bump clap from 4.6.9 to 4.6.10 (#2071) (by @dependabot[bot]) - #2071
- bump sigstore/cosign-installer from 4.1.3 to 4.1.4 (#2074) (by @dependabot[bot]) - #2074
- bump ahash from 0.8.14 to 0.8.15 (#2089) (by @dependabot[bot]) - #2089
- bump lru from 0.18.5 to 0.19.2 (#2090) (by @dependabot[bot]) - #2090
- bump ipnet from 2.12.2 to 2.12.3 (#2097) (by @dependabot[bot]) - #2097

### 🧪 Testing
- run S3 persistence tests against floci instead of LocalStack (#2084) (by @chriswk) - #2084

### ⚙️ Miscellaneous Tasks
- generate per-target SBOMs with sbom-attest and embed them in images (#2055) (by @chriswk) - #2055
- utoipa 6.0.0 with related patches (#2087) (by @chriswk) - #2087
- *(consumption)* add empty consumption crate (#2100) (by @ppicom)
- bumd example rust versions (#2105) (by @sighphyre) - #2105
