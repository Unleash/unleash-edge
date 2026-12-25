
## [unleash-edge-v20.10.1] - 2026-12-24

## [unleash-edge-v20.10.0] - 2026-12-23

### 🚀 Features
- limit the memory unsent usage reports can take (#2191) (by @ppicom) - #2191

## [unleash-edge-v20.9.0] - 2026-12-22

## [unleash-edge-v20.8.0] - 2026-12-21

### 🚀 Features
- put usage counting behind a hidden --usage-reports flag (#2178) (by @ppicom) - #2178

## [unleash-edge-v20.7.0] - 2026-12-03

### 🚀 Features
- opt-in to fail frontend requests when context enrichment fails (#2093) (by @HenrikBacher) - #2093

### 🐛 Bug Fixes
- bound token cache growth driven by unauthenticated input (#2081) (by @chriswk) - #2081

## [unleash-edge-v20.6.5] - 2026-11-17

## [unleash-edge-v20.6.4] - 2026-11-04

## [unleash-edge-v20.6.3] - 2026-10-29

## [unleash-edge-v20.6.2] - 2026-10-27

## [unleash-edge-v20.6.1] - 2026-10-22

### ⚙️ Miscellaneous Tasks
- bump dependencies (#1952) (by @chriswk) - #1952

## [unleash-edge-v20.6.0] - 2026-10-07

### 🚀 Features
- expose context enrichers to public API (#1833) (by @sighphyre) - #1833
- allow custom prom headers (#1898) (by @sighphyre) - #1898

### 🐛 Bug Fixes
- only keep requested environments from HMAC/tokens (#1881) (by @chriswk) - #1881

## [unleash-edge-v20.5.0] - 2026-08-27

## [unleash-edge-v20.4.1] - 2026-07-28

## [unleash-edge-v20.4.0] - 2026-07-17

## [unleash-edge-v20.3.1] - 2026-06-18

## [unleash-edge-v20.3.0] - 2026-06-09

### 🚀 Features
- expose s3 force path style argument on CLI (#1652) (by @sighphyre) - #1652

### ⚙️ Miscellaneous Tasks
- dep upgrades and release flow (#1655) (by @chriswk) - #1655
# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [20.2.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.2.3...unleash-edge-cli-v20.2.4) - 2026-06-01

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.2.2...unleash-edge-cli-v20.2.3) - 2026-05-22

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.2.1...unleash-edge-cli-v20.2.2) - 2026-05-14

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.1...unleash-edge-cli-v20.2.1) - 2026-05-11

### 🚀 Features
- added hostname and ec2 instance id ([#1531](https://github.com/unleash/unleash-edge/issues/1531)) (by @chriswk) - #1531

### Contributors

* @chriswk

## [20.1.10](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.9...unleash-edge-cli-v20.1.10) - 2026-02-24

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.9](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.8...unleash-edge-cli-v20.1.9) - 2026-02-23

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.8](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.1...unleash-edge-cli-v20.1.8) - 2026-02-16

### 🚀 Features
- hmac client token acquisition ([#1424](https://github.com/unleash/unleash-edge/issues/1424)) (by @chriswk) - #1424

### 💼 Other
- added client_id to prometheus exporting ([#1397](https://github.com/unleash/unleash-edge/issues/1397)) (by @chriswk) - #1397

### Contributors

* @chriswk

## [20.1.7](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.1...unleash-edge-cli-v20.1.7) - 2026-01-27

### 🚀 Features
- add Opentelemetry tracing support to enterprise ([#1372](https://github.com/unleash/unleash-edge/issues/1372)) (by @chriswk) - #1372

### Contributors

* @chriswk

## [20.1.6](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.5...unleash-edge-cli-v20.1.6) - 2025-11-27

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.5](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.4...unleash-edge-cli-v20.1.5) - 2025-11-20

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.1.0...unleash-edge-cli-v20.1.1) - 2025-10-31

### ⚙️ Miscellaneous Tasks
- feature gate cli args ([#1256](https://github.com/unleash/unleash-edge/issues/1256)) (by @sighphyre) - #1256
- move enterprise features to their own folder ([#1254](https://github.com/unleash/unleash-edge/issues/1254)) (by @sighphyre) - #1254

### Contributors

* @sighphyre

## [20.1.0](https://github.com/Unleash/unleash-edge/compare/unleash-edge-cli-v20.0.0...unleash-edge-cli-v20.1.0) - 2025-10-10

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.0.0](https://github.com/Unleash/unleash-edge/releases/tag/unleash-edge-cli-v20.0.0) - 2025-10-06

### 🚀 Features
- allow explicit * in CORS origin ([#1174](https://github.com/unleash/unleash-edge/issues/1174)) (by @nunogois) - #1174
- [**breaking**] Migrate off Actix to Axum ([#1109](https://github.com/unleash/unleash-edge/issues/1109)) (by @chriswk) - #1109

### 🐛 Bug Fixes
- *(cargo)* allow publish of subcrates of binary crate (by @chriswk)
- *(cargo)* move dependency declarations for sub-crates into workspace (by @chriswk)
- *(version)* Add version to each crate (by @chriswk)
- *(publish)* set publish false for everything but unleash-edge crate ([#1151](https://github.com/unleash/unleash-edge/issues/1151)) (by @chriswk)

### 💼 Other
- Revert "fix(version): Add version to each crate" (by @chriswk)

### ⚙️ Miscellaneous Tasks
- release v20.0.0 ([#1143](https://github.com/unleash/unleash-edge/issues/1143)) (by @unleash-bot[bot]) - #1143

### Contributors

* @chriswk
* @unleash-bot[bot]
* @nunogois
