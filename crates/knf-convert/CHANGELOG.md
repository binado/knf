# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- [**breaking**] `ReadError::NotUtf8` identifies readable files with invalid UTF-8. Downstream exhaustive matches on `ReadError` must handle the new variant.

## [0.9.0](https://github.com/binado/knf/compare/knf-convert-v0.8.1...knf-convert-v0.9.0) - 2026-11-21

### Added

- [**breaking**] unify configuration layers on knf::Value ([#82](https://github.com/binado/knf/pull/82))

## [0.8.1](https://github.com/binado/knf/compare/knf-convert-v0.8.0...knf-convert-v0.8.1) - 2026-11-20

### Fixed

- support YAML output in the Python API ([#79](https://github.com/binado/knf/pull/79))

## [0.8.0](https://github.com/binado/knf/compare/knf-convert-v0.7.1...knf-convert-v0.8.0) - 2026-11-20

### Added

- *(cli)* add YAML output ([#78](https://github.com/binado/knf/pull/78))
- run commands with resolved config and add conversion and Python helpers ([#69](https://github.com/binado/knf/pull/69))

### Other

- split AGENTS.md and clean up invariant-enforcing comments ([#72](https://github.com/binado/knf/pull/72))
