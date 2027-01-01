
## [unleash-edge-v20.10.1] - 2026-12-24

## [unleash-edge-v20.10.0] - 2026-12-23

## [unleash-edge-v20.9.0] - 2026-12-22

### 🚀 Features
- expose a feature state fingerprint per Edge environment (#2177) (by @gastonfournier) - #2177

## [unleash-edge-v20.8.0] - 2026-12-21

### 🐛 Bug Fixes
- update rustls and change to aws-lc-rs (#2154) (by @chriswk) - #2154

### ⚙️ Miscellaneous Tasks
- silence rustls ring provider deprecation (#2153) (by @ppicom) - #2153

## [unleash-edge-v20.7.0] - 2026-12-03

## [unleash-edge-v20.6.5] - 2026-11-17

## [unleash-edge-v20.6.4] - 2026-11-04

## [unleash-edge-v20.6.3] - 2026-10-29

## [unleash-edge-v20.6.2] - 2026-10-27

## [unleash-edge-v20.6.1] - 2026-10-22

### ⚙️ Miscellaneous Tasks
- bump dependencies (#1952) (by @chriswk) - #1952

## [unleash-edge-v20.6.0] - 2026-10-07

### 🚀 Features
- metrics for discarded feature state and failed background refreshes (#1755) (by @gastonfournier) - #1755

### ⚙️ Miscellaneous Tasks
- instance data sending for context enrichers (#1883) (by @sighphyre) - #1883

## [unleash-edge-v20.5.0] - 2026-08-27

### 🚀 Features
- add SDK flavor to Edge's frontend client metadata (#1763) (by @irstavr) - #1763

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

## [20.2.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.0...unleash-edge-feature-refresh-v20.2.4) - 2026-06-01

### ⚙️ Miscellaneous Tasks
- upgrade rustls-webpki ([#1634](https://github.com/unleash/unleash-edge/issues/1634)) (by @sighphyre) - #1634

### Contributors

* @sighphyre

## [20.2.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.0...unleash-edge-feature-refresh-v20.2.3) - 2026-05-22

### 🚀 Features
- allow backup to persist and restore streaming ids ([#1603](https://github.com/unleash/unleash-edge/issues/1603)) (by @sighphyre) - #1603

### 🐛 Bug Fixes
- allow streaming to survive mid stream hydrations ([#1609](https://github.com/unleash/unleash-edge/issues/1609)) (by @sighphyre) - #1609
- allow backups to correctly hydrate in streaming mode ([#1601](https://github.com/unleash/unleash-edge/issues/1601)) (by @sighphyre) - #1601

### Contributors

* @sighphyre

## [20.2.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.2.1...unleash-edge-feature-refresh-v20.2.2) - 2026-05-14

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.0...unleash-edge-feature-refresh-v20.2.1) - 2026-05-11

### 🐛 Bug Fixes
- idle timeout on half-open stream ([#1583](https://github.com/unleash/unleash-edge/issues/1583)) (by @gastonfournier) - #1583

### Contributors

* @gastonfournier

## [20.1.10](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.9...unleash-edge-feature-refresh-v20.1.10) - 2026-02-24

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.9](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.8...unleash-edge-feature-refresh-v20.1.9) - 2026-02-23

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.8](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.0...unleash-edge-feature-refresh-v20.1.8) - 2026-02-16

### 🚀 Features
- reconnect to stream using last event id ([#1434](https://github.com/unleash/unleash-edge/issues/1434)) (by @gastonfournier) - #1434

### ⚙️ Miscellaneous Tasks
- add more debug logs to understand how edge is connecting to Unleash ([#1435](https://github.com/unleash/unleash-edge/issues/1435)) (by @gastonfournier) - #1435

### Contributors

* @gastonfournier

## [20.1.7](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.0...unleash-edge-feature-refresh-v20.1.7) - 2026-01-27

### 🚀 Features
- add revisionId to things updated by refreshers ([#1378](https://github.com/unleash/unleash-edge/issues/1378)) (by @chriswk) - #1378
- add Opentelemetry tracing support to enterprise ([#1372](https://github.com/unleash/unleash-edge/issues/1372)) (by @chriswk) - #1372
- added revision id and last update to prometheus metrics ([#1371](https://github.com/unleash/unleash-edge/issues/1371)) (by @chriswk) - #1371

### Contributors

* @chriswk

## [20.1.6](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.5...unleash-edge-feature-refresh-v20.1.6) - 2025-11-27

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.5](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.4...unleash-edge-feature-refresh-v20.1.5) - 2025-11-20

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.3...unleash-edge-feature-refresh-v20.1.4) - 2025-11-13

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.2...unleash-edge-feature-refresh-v20.1.3) - 2025-11-06

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.1.0...unleash-edge-feature-refresh-v20.1.1) - 2025-10-31

### ⚙️ Miscellaneous Tasks
- feature gate cli args ([#1256](https://github.com/unleash/unleash-edge/issues/1256)) (by @sighphyre) - #1256
- move enterprise features to their own folder ([#1254](https://github.com/unleash/unleash-edge/issues/1254)) (by @sighphyre) - #1254

### Contributors

* @sighphyre

## [20.1.0](https://github.com/Unleash/unleash-edge/compare/unleash-edge-feature-refresh-v20.0.0...unleash-edge-feature-refresh-v20.1.0) - 2025-10-10

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.0.0](https://github.com/Unleash/unleash-edge/releases/tag/unleash-edge-feature-refresh-v20.0.0) - 2025-10-06

### 🚀 Features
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
