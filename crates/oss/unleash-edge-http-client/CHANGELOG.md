
## [unleash-edge-v20.11.0] - 2026-12-25

### 🚀 Features
- act on the result of each usage report (#2195) (by @ppicom) - #2195

## [unleash-edge-v20.10.0] - 2026-12-23

### 🚀 Features
- retry usage reports until upstream stores them (#2189) (by @ppicom) - #2189

## [unleash-edge-v20.9.0] - 2026-12-22

## [unleash-edge-v20.8.0] - 2026-12-21

### 🚀 Features
- add a client call that posts usage reports (#2179) (by @ppicom) - #2179
- seal each usage window and send it upstream as a report (#2180) (by @ppicom) - #2180

### 🐛 Bug Fixes
- update rustls and change to aws-lc-rs (#2154) (by @chriswk) - #2154

### ⚙️ Miscellaneous Tasks
- silence rustls ring provider deprecation (#2153) (by @ppicom) - #2153

## [unleash-edge-v20.7.0] - 2026-12-03

### 🐛 Bug Fixes
- bound token cache growth driven by unauthenticated input (#2081) (by @chriswk) - #2081

## [unleash-edge-v20.6.5] - 2026-11-17

## [unleash-edge-v20.6.4] - 2026-11-04

## [unleash-edge-v20.6.3] - 2026-10-29

## [unleash-edge-v20.6.2] - 2026-10-27

## [unleash-edge-v20.6.1] - 2026-10-22

### 🐛 Bug Fixes
- *(instance-data)* recover from failed upstream posts (#1950) (by @irstavr)

### ⚙️ Miscellaneous Tasks
- bump dependencies (#1952) (by @chriswk) - #1952

## [unleash-edge-v20.6.0] - 2026-10-07

### 🐛 Bug Fixes
- make sure we allow startup even if Unleash can't be reached (#1875) (by @chriswk) - #1875

## [unleash-edge-v20.5.0] - 2026-08-27

## [unleash-edge-v20.4.1] - 2026-07-28

## [unleash-edge-v20.4.0] - 2026-07-17

## [unleash-edge-v20.3.1] - 2026-06-18

## [unleash-edge-v20.3.0] - 2026-06-09

### ⚙️ Miscellaneous Tasks
- dep upgrades and release flow (#1655) (by @chriswk) - #1655
# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [20.2.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.2.3...unleash-edge-http-client-v20.2.4) - 2026-06-01

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.2.2...unleash-edge-http-client-v20.2.3) - 2026-05-22

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.2.1...unleash-edge-http-client-v20.2.2) - 2026-05-14

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.1...unleash-edge-http-client-v20.2.1) - 2026-05-11

### 🚀 Features
- added hostname and ec2 instance id ([#1531](https://github.com/unleash/unleash-edge/issues/1531)) (by @chriswk) - #1531

### Contributors

* @chriswk

## [20.1.10](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.1...unleash-edge-http-client-v20.1.10) - 2026-02-24

### ⚙️ Miscellaneous Tasks
- initial work on no longer using CliArgs longer than we need ([#1451](https://github.com/unleash/unleash-edge/issues/1451)) (by @chriswk) - #1451

### Contributors

* @chriswk

## [20.1.9](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.1...unleash-edge-http-client-v20.1.9) - 2026-02-23

### 🐛 Bug Fixes
- unleash expects path to be /edge/issue-token ([#1445](https://github.com/unleash/unleash-edge/issues/1445)) (by @chriswk) - #1445

### ⚙️ Miscellaneous Tasks
- updated rand and serde_qs ([#1437](https://github.com/unleash/unleash-edge/issues/1437)) (by @chriswk) - #1437

### Contributors

* @chriswk

## [20.1.8](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.1...unleash-edge-http-client-v20.1.8) - 2026-02-16

### 🚀 Features
- hmac client token acquisition ([#1424](https://github.com/unleash/unleash-edge/issues/1424)) (by @chriswk) - #1424

### Contributors

* @chriswk

## [20.1.7](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.1...unleash-edge-http-client-v20.1.7) - 2026-01-27

### 🚀 Features
- add Opentelemetry tracing support to enterprise ([#1372](https://github.com/unleash/unleash-edge/issues/1372)) (by @chriswk) - #1372

### Contributors

* @chriswk

## [20.1.6](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.5...unleash-edge-http-client-v20.1.6) - 2025-11-27

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.5](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.4...unleash-edge-http-client-v20.1.5) - 2025-11-20

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.3...unleash-edge-http-client-v20.1.4) - 2025-11-13

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.2...unleash-edge-http-client-v20.1.3) - 2025-11-06

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.1...unleash-edge-http-client-v20.1.2) - 2025-11-05

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-http-client-v20.1.0...unleash-edge-http-client-v20.1.1) - 2025-10-31

### ⚙️ Miscellaneous Tasks
- move enterprise features to their own folder ([#1254](https://github.com/unleash/unleash-edge/issues/1254)) (by @sighphyre) - #1254

### Contributors

* @sighphyre

## [20.0.0](https://github.com/Unleash/unleash-edge/releases/tag/unleash-edge-http-client-v20.0.0) - 2025-10-06

### 🚀 Features
- [**breaking**] Migrate off Actix to Axum ([#1109](https://github.com/unleash/unleash-edge/issues/1109)) (by @chriswk) - #1109

### 🐛 Bug Fixes
- *(cargo)* allow publish of subcrates of binary crate (by @chriswk)
- *(cargo)* move dependency declarations for sub-crates into workspace (by @chriswk)
- *(version)* Add version to each crate (by @chriswk)
- smooth out metrics load by using a bounded stream rather than concurrent loop ([#1190](https://github.com/unleash/unleash-edge/issues/1190)) (by @sighphyre) - #1190
- *(socket)* Setup slow loris protection. ([#1188](https://github.com/unleash/unleash-edge/issues/1188)) (by @chriswk)
- *(prometheus)* incorrect metrics cardinality (by @chriswk)
- *(metrics)* Add error message from 403/401 response from unleash to logs ([#1177](https://github.com/unleash/unleash-edge/issues/1177)) (by @chriswk)
- *(publish)* set publish false for everything but unleash-edge crate ([#1151](https://github.com/unleash/unleash-edge/issues/1151)) (by @chriswk)

### 💼 Other
- Revert "fix(version): Add version to each crate" (by @chriswk)

### ⚙️ Miscellaneous Tasks
- release v20.0.0 ([#1143](https://github.com/unleash/unleash-edge/issues/1143)) (by @unleash-bot[bot]) - #1143
- redact trace level token in send metrics (by @sighphyre)

### Contributors

* @chriswk
* @unleash-bot[bot]
* @sighphyre
