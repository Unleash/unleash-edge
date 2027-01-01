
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

### ⚙️ Miscellaneous Tasks
- bump dependencies (#1952) (by @chriswk) - #1952

## [unleash-edge-v20.6.0] - 2026-10-07

## [unleash-edge-v20.5.0] - 2026-08-27

### 🚀 Features
- add SDK flavor to Edge's frontend client metadata (#1763) (by @irstavr) - #1763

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

## [20.2.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.0...unleash-edge-client-api-v20.2.4) - 2026-06-01

### 🚀 Features
- add single client feature endpoint ([#1639](https://github.com/unleash/unleash-edge/issues/1639)) (by @sighphyre) - #1639

### 📚 Documentation
- openapi docs ([#1640](https://github.com/unleash/unleash-edge/issues/1640)) (by @sighphyre) - #1640

### Contributors

* @sighphyre

## [20.2.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.0...unleash-edge-client-api-v20.2.3) - 2026-05-22

### 🐛 Bug Fixes
- allow metrics buckets to be missing to support ([#1618](https://github.com/unleash/unleash-edge/issues/1618)) (by @sighphyre) - #1618

### Contributors

* @sighphyre

## [20.2.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.2.1...unleash-edge-client-api-v20.2.2) - 2026-05-14

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.2.0...unleash-edge-client-api-v20.2.1) - 2026-05-11

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.10](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.9...unleash-edge-client-api-v20.1.10) - 2026-02-24

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.9](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.8...unleash-edge-client-api-v20.1.9) - 2026-02-23

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.8](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.0...unleash-edge-client-api-v20.1.8) - 2026-02-16

### 🚀 Features
- resume streaming from Last-Event-ID to avoid hydration on reconnect ([#1436](https://github.com/unleash/unleash-edge/issues/1436)) (by @gastonfournier) - #1436

### Contributors

* @gastonfournier

## [20.1.7](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.6...unleash-edge-client-api-v20.1.7) - 2026-01-27

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.6](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.5...unleash-edge-client-api-v20.1.6) - 2025-11-27

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.5](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.4...unleash-edge-client-api-v20.1.5) - 2025-11-20

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.2...unleash-edge-client-api-v20.1.3) - 2025-11-06

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-client-api-v20.1.0...unleash-edge-client-api-v20.1.1) - 2025-10-31

### ⚙️ Miscellaneous Tasks
- move enterprise features to their own folder ([#1254](https://github.com/unleash/unleash-edge/issues/1254)) (by @sighphyre) - #1254

### Contributors

* @sighphyre

## [20.0.0](https://github.com/Unleash/unleash-edge/releases/tag/unleash-edge-client-api-v20.0.0) - 2025-10-06

### 🚀 Features
- impact metrics histogram ([#1187](https://github.com/unleash/unleash-edge/issues/1187)) (by @kwasniew) - #1187
- [**breaking**] Migrate off Actix to Axum ([#1109](https://github.com/unleash/unleash-edge/issues/1109)) (by @chriswk) - #1109

### 🐛 Bug Fixes
- *(cargo)* allow publish of subcrates of binary crate (by @chriswk)
- *(cargo)* move dependency declarations for sub-crates into workspace (by @chriswk)
- *(version)* Add version to each crate (by @chriswk)
- readd observability data endpoint ([#1182](https://github.com/unleash/unleash-edge/issues/1182)) (by @chriswk) - #1182
- *(publish)* set publish false for everything but unleash-edge crate ([#1151](https://github.com/unleash/unleash-edge/issues/1151)) (by @chriswk)

### 💼 Other
- Revert "fix(version): Add version to each crate" (by @chriswk)

### ⚙️ Miscellaneous Tasks
- release v20.0.0 ([#1143](https://github.com/unleash/unleash-edge/issues/1143)) (by @unleash-bot[bot]) - #1143
- add trace logging to validator middleware to help debug geotab… ([#1192](https://github.com/unleash/unleash-edge/issues/1192)) (by @chriswk) - #1192

### Contributors

* @chriswk
* @unleash-bot[bot]
* @kwasniew
