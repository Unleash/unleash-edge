
## [unleash-edge-v20.11.0] - 2026-12-25

## [unleash-edge-v20.10.0] - 2026-12-23

## [unleash-edge-v20.9.0] - 2026-12-22

## [unleash-edge-v20.8.0] - 2026-12-21

### 🚀 Features
- parse token keys from v1 tokens and v2 selectors (#2161) (by @ppicom) - #2161
- add a client call that posts usage reports (#2179) (by @ppicom) - #2179

## [unleash-edge-v20.7.0] - 2026-12-03

### 🚀 Features
- opt-in to fail frontend requests when context enrichment fails (#2093) (by @HenrikBacher) - #2093

### 🐛 Bug Fixes
- bound token cache growth driven by unauthenticated input (#2081) (by @chriswk) - #2081
- token redaction for v2 (#2086) (by @gastonfournier) - #2086
- resolve license enum state correctly (#2106) (by @sighphyre) - #2106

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

### 🐛 Bug Fixes
- only keep requested environments from HMAC/tokens (#1881) (by @chriswk) - #1881

### ⚙️ Miscellaneous Tasks
- instance data sending for context enrichers (#1883) (by @sighphyre) - #1883

## [unleash-edge-v20.5.0] - 2026-08-27

### ⚙️ Miscellaneous Tasks
- different redacted format for v2 tokens (#1803) (by @sighphyre) - #1803

## [unleash-edge-v20.4.1] - 2026-07-28

## [unleash-edge-v20.4.0] - 2026-07-17

### 🚀 Features
- send token usage downstream (#1709) (by @gastonfournier) - #1709

## [unleash-edge-v20.3.1] - 2026-06-18

## [unleash-edge-v20.3.0] - 2026-06-09

### ⚙️ Miscellaneous Tasks
- dep upgrades and release flow (#1655) (by @chriswk) - #1655
# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [20.2.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.2.3...unleash-edge-types-v20.2.4) - 2026-06-01

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.2.2...unleash-edge-types-v20.2.3) - 2026-05-22

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.1...unleash-edge-types-v20.2.2) - 2026-05-14

### 🐛 Bug Fixes
- unprocessable error on instance data with daisy chaining ([#1594](https://github.com/unleash/unleash-edge/issues/1594)) (by @sighphyre) - #1594

### Contributors

* @sighphyre

## [20.2.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.1...unleash-edge-types-v20.2.1) - 2026-05-11

### ⚙️ Miscellaneous Tasks
- fix expect log to show correct url ([#1578](https://github.com/unleash/unleash-edge/issues/1578)) (by @thomasheartman) - #1578

### Contributors

* @thomasheartman

## [20.1.10](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.9...unleash-edge-types-v20.1.10) - 2026-02-24

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.9](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.8...unleash-edge-types-v20.1.9) - 2026-02-23

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.8](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.1...unleash-edge-types-v20.1.8) - 2026-02-16

### 🚀 Features
- enforce 1 token per env ([#1426](https://github.com/unleash/unleash-edge/issues/1426)) (by @gastonfournier) - #1426
- hmac client token acquisition ([#1424](https://github.com/unleash/unleash-edge/issues/1424)) (by @chriswk) - #1424

### 🐛 Bug Fixes
- make clippy work again on CI ([#1432](https://github.com/unleash/unleash-edge/issues/1432)) (by @sighphyre) - #1432

### 💼 Other
- change return code for frontend not hydrated ([#1421](https://github.com/unleash/unleash-edge/issues/1421)) (by @chriswk) - #1421

### ⚙️ Miscellaneous Tasks
- copy over Host header extraction from axum-extra ([#1385](https://github.com/unleash/unleash-edge/issues/1385)) (by @chriswk) - #1385

### Contributors

* @gastonfournier
* @chriswk
* @sighphyre

## [20.1.7](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.1...unleash-edge-types-v20.1.7) - 2026-01-27

### 🚀 Features
- add revisionId to things updated by refreshers ([#1378](https://github.com/unleash/unleash-edge/issues/1378)) (by @chriswk) - #1378
- add Opentelemetry tracing support to enterprise ([#1372](https://github.com/unleash/unleash-edge/issues/1372)) (by @chriswk) - #1372

### Contributors

* @chriswk

## [20.1.6](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.5...unleash-edge-types-v20.1.6) - 2025-11-27

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.5](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.4...unleash-edge-types-v20.1.5) - 2025-11-20

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.1...unleash-edge-types-v20.1.2) - 2025-11-05

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-types-v20.1.0...unleash-edge-types-v20.1.1) - 2025-10-31

### ⚙️ Miscellaneous Tasks
- move enterprise features to their own folder ([#1254](https://github.com/unleash/unleash-edge/issues/1254)) (by @sighphyre) - #1254

### Contributors

* @sighphyre

## [20.0.0](https://github.com/Unleash/unleash-edge/releases/tag/unleash-edge-types-v20.0.0) - 2025-10-06

### 🚀 Features
- [**breaking**] Migrate off Actix to Axum ([#1109](https://github.com/unleash/unleash-edge/issues/1109)) (by @chriswk) - #1109

### 🐛 Bug Fixes
- *(cargo)* allow publish of subcrates of binary crate (by @chriswk)
- *(version)* Add version to each crate (by @chriswk)
- env variable is EDGE_HOSTING (by @chriswk)
- smooth out metrics load by using a bounded stream rather than concurrent loop ([#1190](https://github.com/unleash/unleash-edge/issues/1190)) (by @sighphyre) - #1190
- readd observability data endpoint ([#1182](https://github.com/unleash/unleash-edge/issues/1182)) (by @chriswk) - #1182
- readded hosting to EdgeInstanceData ([#1175](https://github.com/unleash/unleash-edge/issues/1175)) (by @chriswk) - #1175
- *(publish)* set publish false for everything but unleash-edge crate ([#1151](https://github.com/unleash/unleash-edge/issues/1151)) (by @chriswk)

### 💼 Other
- Revert "fix(version): Add version to each crate" (by @chriswk)

### ⚙️ Miscellaneous Tasks
- release v20.0.0 ([#1143](https://github.com/unleash/unleash-edge/issues/1143)) (by @unleash-bot[bot]) - #1143

### Contributors

* @chriswk
* @unleash-bot[bot]
* @sighphyre
