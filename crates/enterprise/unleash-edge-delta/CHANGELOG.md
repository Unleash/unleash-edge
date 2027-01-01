
## [unleash-edge-v20.10.1] - 2026-12-24

## [unleash-edge-v20.10.0] - 2026-12-23

## [unleash-edge-v20.9.0] - 2026-12-22

## [unleash-edge-v20.8.0] - 2026-12-21

## [unleash-edge-v20.7.0] - 2026-12-03

## [unleash-edge-v20.6.5] - 2026-11-17

## [unleash-edge-v20.6.4] - 2026-11-04

## [unleash-edge-v20.6.3] - 2026-10-29

## [unleash-edge-v20.6.2] - 2026-10-27

## [unleash-edge-v20.6.1] - 2026-10-22

## [unleash-edge-v20.6.0] - 2026-10-07

### 🐛 Bug Fixes
- only keep requested environments from HMAC/tokens (#1881) (by @chriswk) - #1881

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

## [20.2.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.2.3...unleash-edge-delta-v20.2.4) - 2026-06-01

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.1.1...unleash-edge-delta-v20.2.3) - 2026-05-22

### 🚀 Features
- allow backup to persist and restore streaming ids ([#1603](https://github.com/unleash/unleash-edge/issues/1603)) (by @sighphyre) - #1603

### 🐛 Bug Fixes
- allow streaming to survive mid stream hydrations ([#1609](https://github.com/unleash/unleash-edge/issues/1609)) (by @sighphyre) - #1609

### Contributors

* @sighphyre

## [20.2.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.2.1...unleash-edge-delta-v20.2.2) - 2026-05-14

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.2.0...unleash-edge-delta-v20.2.1) - 2026-05-11

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.10](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.1.9...unleash-edge-delta-v20.1.10) - 2026-02-24

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.9](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.1.8...unleash-edge-delta-v20.1.9) - 2026-02-23

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.8](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.1.1...unleash-edge-delta-v20.1.8) - 2026-02-16

### 🐛 Bug Fixes
- make clippy work again on CI ([#1432](https://github.com/unleash/unleash-edge/issues/1432)) (by @sighphyre) - #1432

### Contributors

* @sighphyre

## [20.1.7](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.1.1...unleash-edge-delta-v20.1.7) - 2026-01-27

### 🚀 Features
- add revisionId to things updated by refreshers ([#1378](https://github.com/unleash/unleash-edge/issues/1378)) (by @chriswk) - #1378

### Contributors

* @chriswk

## [20.1.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.1.1...unleash-edge-delta-v20.1.2) - 2025-11-05

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-delta-v20.1.0...unleash-edge-delta-v20.1.1) - 2025-10-31

### ⚙️ Miscellaneous Tasks
- remove accidentally duplicated files ([#1259](https://github.com/unleash/unleash-edge/issues/1259)) (by @sighphyre) - #1259
- move enterprise features to their own folder ([#1254](https://github.com/unleash/unleash-edge/issues/1254)) (by @sighphyre) - #1254

### Contributors

* @sighphyre

## [20.0.0](https://github.com/Unleash/unleash-edge/releases/tag/unleash-edge-delta-v20.0.0) - 2025-10-06

### 🚀 Features
- [**breaking**] Migrate off Actix to Axum ([#1109](https://github.com/unleash/unleash-edge/issues/1109)) (by @chriswk) - #1109

### 🐛 Bug Fixes
- *(cargo)* allow publish of subcrates of binary crate (by @chriswk)
- *(cargo)* move dependency declarations for sub-crates into workspace (by @chriswk)
- *(version)* Add version to each crate (by @chriswk)
- *(publish)* set publish false for everything but unleash-edge crate ([#1151](https://github.com/unleash/unleash-edge/issues/1151)) (by @chriswk)

### 💼 Other
- Revert "fix(version): Add version to each crate" (by @chriswk)

### Contributors

* @chriswk
