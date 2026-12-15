# Local rendering components

These independent programs run locally. Sources for the exact upstream releases:

- [Kroki 0.38.0](https://github.com/yuzutech/kroki/tree/v0.38.0) — MIT, see the upstream LICENSE.
- [PlantUML 1.2026.10](https://github.com/plantuml/plantuml/tree/v1.2026.10) — GPL; see the jar's license.
- [D2 0.11.0](https://github.com/terrastruct/d2/tree/v0.11.0) — MPL 2.0; see `d2/LICENSE.txt` and
  `d2/THIRD_PARTY_NOTICES.txt`.
- [Eclipse Temurin](https://github.com/adoptium/temurin21-binaries/releases/tag/jdk-21.0.13.1%2B2)
  21.0.13.1+2 — OpenJDK GPLv2 with Classpath Exception; see `jre/legal/`.

Native rendering and editing also use these Rust libraries (exact versions in `Cargo.lock`):

- [mermaid-rs-renderer](https://crates.io/crates/mermaid-rs-renderer) — MIT.
- [syntect](https://crates.io/crates/syntect) — MIT; see upstream notices for bundled syntaxes and themes.
- [similar](https://crates.io/crates/similar) — Apache-2.0.

This developer build is for local validation, not a distributable release. Review licenses and source distribution
obligations, assemble the complete notices and perform platform signing before distribution.
