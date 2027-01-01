
## [unleash-edge-v20.11.0] - 2027-01-01

### 🧪 Testing
- wait for container ports before using them (#2197) (by @ppicom) - #2197

## [unleash-edge-v20.10.0] - 2026-12-23

## [unleash-edge-v20.9.0] - 2026-12-22

## [unleash-edge-v20.8.0] - 2026-12-21

### 🐛 Bug Fixes
- update rustls and change to aws-lc-rs (#2154) (by @chriswk) - #2154

### ⚙️ Miscellaneous Tasks
- silence rustls ring provider deprecation (#2153) (by @ppicom) - #2153

## [unleash-edge-v20.7.0] - 2026-12-03

### 🐛 Bug Fixes
- bound token cache growth driven by unauthenticated input (#2081) (by @chriswk) - #2081

### 🧪 Testing
- run S3 persistence tests against floci instead of LocalStack (#2084) (by @chriswk) - #2084

## [unleash-edge-v20.6.5] - 2026-11-17

## [unleash-edge-v20.6.4] - 2026-11-04

## [unleash-edge-v20.6.3] - 2026-10-29

## [unleash-edge-v20.6.2] - 2026-10-27

## [unleash-edge-v20.6.1] - 2026-10-22

### ⚙️ Miscellaneous Tasks
- bump dependencies (#1952) (by @chriswk) - #1952

## [unleash-edge-v20.6.0] - 2026-10-07

## [unleash-edge-v20.5.0] - 2026-08-27

## [unleash-edge-v20.4.1] - 2026-07-28

## [unleash-edge-v20.4.0] - 2026-07-17

## [unleash-edge-v20.3.1] - 2026-06-18

### ⚙️ Miscellaneous Tasks
- Add more debug logging (#1672) (by @krzychukula) - #1672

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

## [20.2.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.2.3...unleash-edge-persistence-v20.2.4) - 2026-06-01

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.1...unleash-edge-persistence-v20.2.3) - 2026-05-22

### 🚀 Features
- allow backup to persist and restore streaming ids ([#1603](https://github.com/unleash/unleash-edge/issues/1603)) (by @sighphyre) - #1603
- add event id backup ([#1602](https://github.com/unleash/unleash-edge/issues/1602)) (by @sighphyre) - #1602

### ⚙️ Miscellaneous Tasks
- bump test containers ([#1619](https://github.com/unleash/unleash-edge/issues/1619)) (by @sighphyre) - #1619

### Contributors

* @sighphyre

## [20.2.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.2.1...unleash-edge-persistence-v20.2.2) - 2026-05-14

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.2.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.2.0...unleash-edge-persistence-v20.2.1) - 2026-05-11

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.10](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.9...unleash-edge-persistence-v20.1.10) - 2026-02-24

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.9](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.8...unleash-edge-persistence-v20.1.9) - 2026-02-23

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.8](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.7...unleash-edge-persistence-v20.1.8) - 2026-02-16

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.6](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.5...unleash-edge-persistence-v20.1.6) - 2025-11-27

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.5](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.4...unleash-edge-persistence-v20.1.5) - 2025-11-20

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.4](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.3...unleash-edge-persistence-v20.1.4) - 2025-11-13

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.3](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.2...unleash-edge-persistence-v20.1.3) - 2025-11-06

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.2](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.1...unleash-edge-persistence-v20.1.2) - 2025-11-05

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.1.1](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.1.0...unleash-edge-persistence-v20.1.1) - 2025-10-31

### ⚙️ Miscellaneous Tasks
- move enterprise features to their own folder ([#1254](https://github.com/unleash/unleash-edge/issues/1254)) (by @sighphyre) - #1254

### Contributors

* @sighphyre

## [20.1.0](https://github.com/Unleash/unleash-edge/compare/unleash-edge-persistence-v20.0.0...unleash-edge-persistence-v20.1.0) - 2025-10-10

### ⚙️ Miscellaneous Tasks
- update Cargo.toml dependencies

## [20.0.0](https://github.com/Unleash/unleash-edge/releases/tag/unleash-edge-persistence-v20.0.0) - 2025-10-06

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
- better logging for s3 ([#1180](https://github.com/unleash/unleash-edge/issues/1180)) (by @sighphyre) - #1180

### Contributors

* @chriswk
* @unleash-bot[bot]
* @sighphyre
