# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.11.0](https://github.com/binado/knf/compare/v0.10.0...v0.11.0) - 2026-12-11

### Added

- [**breaking**] support bounded jq expressions in knf interpolation ([#107](https://github.com/binado/knf/pull/107))

### Other

- publish an example-driven knf guide with mdBook and GitHub Pages
- enable clippy pedantic lints ([#105](https://github.com/binado/knf/pull/105))
- configure lints in the workspace table ([#103](https://github.com/binado/knf/pull/103))

## [0.10.0](https://github.com/binado/knf/compare/v0.9.0...v0.10.0) - 2026-12-01

### Added

- [**breaking**] preview merge precedence and remove redundant APIs ([#100](https://github.com/binado/knf/pull/100))
- *(python)* [**breaking**] merge in-memory layers through the Rust pipeline ([#91](https://github.com/binado/knf/pull/91))

### Fixed

- [**breaking**] name the failing input, key and file in diagnostics ([#98](https://github.com/binado/knf/pull/98))

### Other

- [**breaking**] consolidate conversion and merge rules and embed the CLI ([#101](https://github.com/binado/knf/pull/101))
- *(convert)* [**breaking**] make option combinations unrepresentable ([#99](https://github.com/binado/knf/pull/99))
- *(interp)* [**breaking**] parse strings once and carry failures in the caches ([#97](https://github.com/binado/knf/pull/97))
- [**breaking**] rename layers to configs ([#94](https://github.com/binado/knf/pull/94))

## [0.9.0](https://github.com/binado/knf/compare/v0.8.1...v0.9.0) - 2026-11-21

### Added

- [**breaking**] unify configuration layers on knf::Value ([#82](https://github.com/binado/knf/pull/82))
- *(cli)* add YAML output ([#78](https://github.com/binado/knf/pull/78))
- run commands with resolved config and add conversion and Python helpers ([#69](https://github.com/binado/knf/pull/69))
- *(python)* expose TOML serialization helpers ([#63](https://github.com/binado/knf/pull/63))
- [**breaking**] remove --strict and make native merge infallible ([#58](https://github.com/binado/knf/pull/58))
- [**breaking**] merge interpolation references as the values they name ([#57](https://github.com/binado/knf/pull/57))
- add configurable object inheritance ([#55](https://github.com/binado/knf/pull/55))
- add interpolation context sources ([#51](https://github.com/binado/knf/pull/51))
- *(cli)* replace --set with -c and add -i alias ([#49](https://github.com/binado/knf/pull/49))
- *(python)* expose shallow key-path globs in load ([#48](https://github.com/binado/knf/pull/48))
- [**breaking**] select shallow replacements with quoted path globs ([#46](https://github.com/binado/knf/pull/46))
- [**breaking**] keep JSON and TOML pipelines native ([#45](https://github.com/binado/knf/pull/45))
- expose shared file discovery and filtering APIs ([#42](https://github.com/binado/knf/pull/42))
- *(cli)* add glob filters for input files ([#40](https://github.com/binado/knf/pull/40))
- add cascading configuration file discovery ([#34](https://github.com/binado/knf/pull/34))
- expose opt-in interpolation in pyknf ([#32](https://github.com/binado/knf/pull/32))

### Fixed

- support YAML output in the Python API ([#79](https://github.com/binado/knf/pull/79))

### Other

- *(cli)* [**breaking**] select input format by file extension only ([#76](https://github.com/binado/knf/pull/76))
- [**breaking**] remove merge-key object inheritance ([#74](https://github.com/binado/knf/pull/74))
- split AGENTS.md and clean up invariant-enforcing comments ([#72](https://github.com/binado/knf/pull/72))
- *(python)* move Python sources and pyproject to repo root ([#71](https://github.com/binado/knf/pull/71))
- condense README, --help text and code comments ([#50](https://github.com/binado/knf/pull/50))
- rename Python API to load ([#35](https://github.com/binado/knf/pull/35))
- publish only the pyknf wheel ([#30](https://github.com/binado/knf/pull/30))

## [0.8.1](https://github.com/binado/knf/compare/knf-cli-v0.8.0...knf-cli-v0.8.1) - 2026-11-20

### Fixed

- support YAML output in the Python API ([#79](https://github.com/binado/knf/pull/79))

## [0.8.0](https://github.com/binado/knf/compare/knf-cli-v0.7.1...knf-cli-v0.8.0) - 2026-11-20

### Added

- *(cli)* add YAML output ([#78](https://github.com/binado/knf/pull/78))
- run commands with resolved config and add conversion and Python helpers ([#69](https://github.com/binado/knf/pull/69))

### Other

- *(cli)* Markdown fixture harness and ported CLI tests ([#77](https://github.com/binado/knf/pull/77))
- *(cli)* [**breaking**] select input format by file extension only ([#76](https://github.com/binado/knf/pull/76))
- *(cli)* [**breaking**] remove --accumulate flag ([#75](https://github.com/binado/knf/pull/75))
- [**breaking**] remove merge-key object inheritance ([#74](https://github.com/binado/knf/pull/74))
- split AGENTS.md and clean up invariant-enforcing comments ([#72](https://github.com/binado/knf/pull/72))
- *(python)* move Python sources and pyproject to repo root ([#71](https://github.com/binado/knf/pull/71))

## [0.7.1](https://github.com/binado/knf/compare/knf-cli-v0.7.0...knf-cli-v0.7.1) - 2026-11-13

### Added

- *(python)* expose TOML serialization helpers ([#63](https://github.com/binado/knf/pull/63))

## [0.7.0](https://github.com/binado/knf/compare/knf-cli-v0.6.0...knf-cli-v0.7.0) - 2026-09-30

### Added

- *(interp)* [**breaking**] interpolate reference bodies ([#61](https://github.com/binado/knf/pull/61))

## [0.6.0](https://github.com/binado/knf/compare/knf-cli-v0.5.1...knf-cli-v0.6.0) - 2026-09-30

### Added

- [**breaking**] remove --strict and make native merge infallible ([#58](https://github.com/binado/knf/pull/58))
- [**breaking**] merge interpolation references as the values they name ([#57](https://github.com/binado/knf/pull/57))
- add configurable object inheritance ([#55](https://github.com/binado/knf/pull/55))

### Other

- drop the error parameter from merge_fields ([#59](https://github.com/binado/knf/pull/59))
- [**breaking**] drop MergeOptions::LAST_WINS ([#53](https://github.com/binado/knf/pull/53))

## [0.5.1](https://github.com/binado/knf/compare/knf-cli-v0.5.0...knf-cli-v0.5.1) - 2026-09-29

### Added

- add interpolation context sources ([#51](https://github.com/binado/knf/pull/51))

## [0.5.0](https://github.com/binado/knf/compare/knf-cli-v0.4.0...knf-cli-v0.5.0) - 2026-09-27

### Added

- *(cli)* replace --set with -c and add -i alias ([#49](https://github.com/binado/knf/pull/49))
- [**breaking**] select shallow replacements with quoted path globs ([#46](https://github.com/binado/knf/pull/46))
- *(python)* expose shallow key-path globs in load ([#48](https://github.com/binado/knf/pull/48))

### Other

- condense README, --help text and code comments ([#50](https://github.com/binado/knf/pull/50))

## [0.4.0](https://github.com/binado/knf/compare/knf-cli-v0.3.3...knf-cli-v0.4.0) - 2026-09-27

### Added

- [**breaking**] keep JSON and TOML pipelines native ([#45](https://github.com/binado/knf/pull/45))
- [**breaking**] accept key paths in --shallow ([#43](https://github.com/binado/knf/pull/43))

## [0.3.3](https://github.com/binado/knf/compare/knf-cli-v0.3.2...knf-cli-v0.3.3) - 2026-09-27

### Added

- expose shared file discovery and filtering APIs ([#42](https://github.com/binado/knf/pull/42))
- *(cli)* accept -l as short flag for --list-files ([#41](https://github.com/binado/knf/pull/41))
- *(cli)* add glob filters for input files ([#40](https://github.com/binado/knf/pull/40))
- add cascading configuration file discovery ([#34](https://github.com/binado/knf/pull/34))

### Other

- parse --accumulate as a typed target ([#37](https://github.com/binado/knf/pull/37))
- rename Python API to load ([#35](https://github.com/binado/knf/pull/35))

## [0.3.2](https://github.com/binado/knf/compare/knf-cli-v0.3.1...knf-cli-v0.3.2) - 2026-09-25

### Added

- expose opt-in interpolation in pyknf ([#32](https://github.com/binado/knf/pull/32))

## [0.3.1](https://github.com/binado/knf/compare/knf-cli-v0.3.0...knf-cli-v0.3.1) - 2026-09-25

### Other

- publish only the pyknf wheel ([#30](https://github.com/binado/knf/pull/30))

## [0.3.0](https://github.com/binado/knf/compare/knf-cli-v0.2.0...knf-cli-v0.3.0) - 2026-09-25

### Added

- [**breaking**] replace per-path merge rules with --shallow ([#22](https://github.com/binado/knf/pull/22))

### Other

- [**breaking**] merge knf-interp and knf-config into knf-core ([#25](https://github.com/binado/knf/pull/25))

## [0.2.0](https://github.com/binado/knf/compare/knf-cli-v0.1.3...knf-cli-v0.2.0) - 2026-08-28

### Other

- [**breaking**] split the pipeline into knf-config and fold knf-dotted away ([#19](https://github.com/binado/knf/pull/19))

## [0.1.3](https://github.com/binado/knf/compare/knf-cli-v0.1.2...knf-cli-v0.1.3) - 2026-08-24

### Added

- --interpolate, variable and environment references ([#15](https://github.com/binado/knf/pull/15))

## [0.1.2](https://github.com/binado/knf/compare/knf-cli-v0.1.1...knf-cli-v0.1.2) - 2026-08-16

### Added

- group merge rules in --help and rename --null-placeholder to --null-as ([#13](https://github.com/binado/knf/pull/13))

## [0.1.1](https://github.com/binado/knf/compare/knf-cli-v0.1.0...knf-cli-v0.1.1) - 2026-08-16

### Added

- --null-placeholder, and drop the null-in-TOML origin trace ([#12](https://github.com/binado/knf/pull/12))
- per-path merge strategies (--append, --replace, --fail) ([#10](https://github.com/binado/knf/pull/10))
