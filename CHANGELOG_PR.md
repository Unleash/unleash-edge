
## [unleash-edge-v20.8.0] - 2026-12-21

### 🚀 Features
- add empty middleware for billable request counting (#2155) (by @ppicom) - #2155
- classify requests as billable or non-billable (#2156) (by @ppicom) - #2156
- bucket billable requests by polling interval (#2158) (by @ppicom) - #2158
- classify each request in the usage middleware (#2159) (by @ppicom) - #2159
- count billable requests per token in a window (#2160) (by @ppicom) - #2160
- parse token keys from v1 tokens and v2 selectors (#2161) (by @ppicom) - #2161
- add a usage sealer task that ticks every minute (#2163) (by @ppicom) - #2163
- open a usage window when Edge starts (#2167) (by @ppicom) - #2167
- swap the usage window every minute (#2168) (by @ppicom) - #2168
- count billable requests into the usage window (#2172) (by @ppicom) - #2172
- put usage counting behind a hidden --usage-reports flag (#2178) (by @ppicom) - #2178
- add a client call that posts usage reports (#2179) (by @ppicom) - #2179
- seal each usage window and send it upstream as a report (#2180) (by @ppicom) - #2180
- count usage from pre-trusted tokens (#2182) (by @ppicom) - #2182

### 🐛 Bug Fixes
- update rustls and change to aws-lc-rs (#2154) (by @chriswk) - #2154
- move to using CLIENT_ID instead of APP_ID for bot tokens (#2176) (by @chriswk) - #2176
- detect release level from commit subjects in custom release PR (#2185) (by @gastonfournier) - #2185

### 💼 Other
- bump http from 1.5.0 to 1.6.0 (#2113) (by @dependabot[bot]) - #2113
- bump serde from 1.0.229 to 1.0.230 (#2139) (by @dependabot[bot]) - #2139
- bump rand from 0.10.4 to 0.10.5 (#2140) (by @dependabot[bot]) - #2140

### 🚜 Refactor
- make usage middleware items private and sort them (#2166) (by @ppicom) - #2166
- move what the usage sealer does into usage.rs (#2173) (by @ppicom) - #2173

### ⚙️ Miscellaneous Tasks
- ignore personal .local.md files (#2131) (by @ppicom) - #2131
- remove empty consumption crate (#2152) (by @ppicom) - #2152
- silence rustls ring provider deprecation (#2153) (by @ppicom) - #2153
- base image upgrade (#2174) (by @chriswk) - #2174

### 🛡️ Security
- bump sha2 from 0.11.1 to 0.11.3 (#2107) (by @dependabot[bot]) - #2107
- bump rustls from 0.23.46 to 0.23.48 (#2110) (by @dependabot[bot]) - #2110
- bump unleash-yggdrasil from 0.21.7 to 0.22.0 (#2112) (by @dependabot[bot]) - #2112
- bump taiki-e/install-action from 2.90.11 to 2.90.13 (#2111) (by @dependabot[bot]) - #2111
- bump taiki-e/install-action from 2.90.13 to 2.90.14 (#2119) (by @dependabot[bot]) - #2119
- bump ahash from 0.8.15 to 0.8.16 (#2121) (by @dependabot[bot]) - #2121
- bump p12-keystore from 0.4.1 to 0.4.2 (#2122) (by @dependabot[bot]) - #2122
- bump redis from 1.8.3 to 1.8.4 (#2125) (by @dependabot[bot]) - #2125
- bump taiki-e/install-action from 2.90.14 to 2.90.16 (#2126) (by @dependabot[bot]) - #2126
- bump serde_json from 1.0.154 to 1.0.157 (#2127) (by @dependabot[bot]) - #2127
- bump hyper from 1.13.0 to 1.13.1 (#2132) (by @dependabot[bot]) - #2132
- bump cookie from 0.18.2 to 0.18.3 (#2096) (by @dependabot[bot]) - #2096
- bump ahash from 0.8.16 to 0.8.17 (#2135) (by @dependabot[bot]) - #2135
- bump taiki-e/install-action from 2.90.16 to 2.90.19 (#2138) (by @dependabot[bot]) - #2138
- bump aws-config from 1.13.4 to 1.14.0 (#2143) (by @dependabot[bot]) - #2143
- bump hyper-util from 0.1.21 to 0.1.22 (#2137) (by @dependabot[bot]) - #2137
- bump chrono from 0.4.45 to 0.4.46 (#2142) (by @dependabot[bot]) - #2142
- bump taiki-e/install-action from 2.90.19 to 2.91.0 (#2164) (by @dependabot[bot]) - #2164
- bump taiki-e/install-action from 2.91.0 to 2.91.1 (#2169) (by @dependabot[bot]) - #2169
- bump taiki-e/install-action from 2.91.1 to 2.91.3 (#2183) (by @dependabot[bot]) - #2183
