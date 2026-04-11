# sazare-ig

**A lightweight FHIR Implementation Guide build tool built with Rust**

*Single-binary IG pipeline — from FSH output to publishable HTML in seconds, not minutes.*

> **sazare** (細石 / さざれ) refers to small pebbles in Japanese — tiny stones that gather over time to form great rocks. This tool takes small FHIR definitions and assembles them into a complete, publishable Implementation Guide.

---

## Features

- **Fast** — Builds JP Core IG (275 resources) in ~4 seconds (release), vs minutes with IG Publisher
- **Single binary** — No Java, no Ruby, no Node.js required
- **Unix pipeline** — Each build step is an independent subcommand, composable as a pipeline
- **FHIR R4** — StructureDefinition, ValueSet, CodeSystem, SearchParameter, Extensions, Examples
- **Snapshot generation** — Merges differential into base definition with datatype expansion
- **Terminology** — Local CodeSystem/ValueSet expansion and binding validation
- **Validation** — Resource structure validation with configurable messages
- **HTML rendering** — Clean, modern HTML with Tera templates and custom CSS injection
- **Packaging** — FHIR npm package (.tgz) with .index.json generation
- **i18n** — All labels and messages configurable via `sazare-ig.toml`
- **FSH-compatible** — Works directly with `fsh-generated/resources/` output from SUSHI

---

## Quick Start

### Prerequisites

- **Rust 1.85+** (2024 edition)

### Build and Run

```bash
git clone https://github.com/user/sazare-ig.git
cd sazare-ig
cargo build --release
```

### Build Your IG

```bash
# Run SUSHI first (if using FSH)
sushi your-ig-project/

# Then build with sazare-ig
./target/release/sazare-ig build your-ig-project/
```

Output is written to `your-ig-project/output/`.

### Verify

```bash
open your-ig-project/output/index.html
```

---

## Pipeline Subcommands

Each step can be run independently:

```bash
sazare-ig build <dir>        # Full pipeline (all steps below)
sazare-ig resolve <dir>      # Resolve package dependencies
sazare-ig snapshot <dir>     # Generate snapshots for StructureDefinitions
sazare-ig validate <dir>     # Validate all resources
sazare-ig render <dir>       # Render HTML pages
sazare-ig package <dir>      # Create .tgz package
```

### Pipeline Flow

```
resolve → snapshot → terminology → validate → render → package
```

| Step | Input | Output |
|------|-------|--------|
| resolve | package.json dependencies | Cached packages in `~/.fhir/packages/` |
| snapshot | StructureDefinition (differential) | StructureDefinition (with snapshot) |
| terminology | ValueSet/CodeSystem references | Expanded value sets, binding validation |
| validate | All resource JSON | Warnings/errors to stdout |
| render | Resources + templates + pages | HTML in `output/` |
| package | All resources | `output/{name}-{version}.tgz` |

---

## Project Structure

sazare-ig expects a project directory with the following layout:

```
your-ig-project/
├── fsh-generated/
│   └── resources/           # FHIR JSON resources (from SUSHI)
│       ├── ImplementationGuide-*.json
│       ├── StructureDefinition-*.json
│       ├── ValueSet-*.json
│       └── ...
├── input/
│   ├── pagecontent/         # Markdown pages
│   │   └── index.md
│   ├── intro-notes/         # Per-resource intro/notes markdown
│   │   ├── StructureDefinition-MyProfile-intro.md
│   │   └── StructureDefinition-MyProfile-notes.md
│   └── includes/            # Markdown link reference definitions
├── sazare-ig.toml           # Optional configuration
├── custom.css               # Optional custom stylesheet
└── output/                  # Generated output
```

---

## Configuration

Create `sazare-ig.toml` in your project root to customize labels, messages, and styling:

```toml
[style]
css = "custom.css"           # Path to custom CSS file

[labels]
home = "Home"
profiles = "Profiles"
extensions = "Extensions"
# ... override any label

[messages]
required_field = "Required field '{field}' is missing"
# ... override any validation message
```

All labels and validation messages have built-in English defaults. Override any key to customize or localize.

### Available Label Keys

Navigation: `home`, `artifacts`, `built_with`
Sections: `introduction`, `snapshot`, `differential`, `bindings`, `constraints`, `notes`, `json`, `context`, `examples`
Index: `profiles`, `extensions`, `valuesets`, `codesystems`, `searchparameters`, `examples`, `other_resources`, `pages`
Table headers: `th_name`, `th_url`, `th_type`, `th_path`, `th_cardinality`, `th_must_support`, `th_description`, `th_code`, `th_display`, `th_definition`, `th_system`, `th_strength`, `th_valueset`, `th_key`, `th_severity`, `th_expression`

### Custom CSS

Reference a CSS file in `[style]` to override the default theme:

```toml
[style]
css = "custom.css"
```

The CSS is injected after the base styles, so you can override any default.

---

## HTML Output

sazare-ig generates clean, modern HTML pages:

- **Artifacts page** (`artifacts.html`) — Index of all profiles, extensions, value sets, code systems, search parameters, and examples
- **Profile pages** — Snapshot/differential element tables with CSS tree hierarchy, terminology bindings, constraints, linked examples
- **ValueSet pages** — Expansion tables and compose definitions
- **CodeSystem pages** — Concept hierarchies
- **SearchParameter pages** — Base resources, search type, FHIRPath expression
- **Example pages** — Individual example resource display
- **Markdown pages** — Rendered from `input/pagecontent/*.md`

### Element Table Features

- CSS-drawn hierarchy lines showing parent-child relationships
- Clickable paths linking to FHIR R4 spec definitions
- Clickable type codes linking to FHIR datatype documentation
- `targetProfile` display (e.g., `Reference(JP_Patient | Organization)`)
- Slice visualization with named slices and slicing markers
- Differential elements filled from snapshot for complete display
- Terminology binding badges with strength indicators

---

## Architecture

```
sazare-ig/
  src/
    main.rs              # CLI (clap)
    build.rs             # Full pipeline orchestration
    config.rs            # sazare-ig.toml configuration
    ig.rs                # IG project loading
    pipeline/
      resolve.rs         # Package dependency resolution
      snapshot.rs        # Snapshot generation
      validate.rs        # Validation
      terminology.rs     # Terminology expansion
      narrative.rs       # HTML narrative generation
      render.rs          # Template rendering
      package.rs         # .tgz packaging
  templates/             # Tera HTML templates
```

### Technology Stack

| Component | Technology |
|-----------|-----------|
| Language | Rust (2024 edition) |
| CLI | clap 4 |
| Templates | Tera |
| Markdown | pulldown-cmark |
| Packaging | tar + flate2 |
| HTTP | reqwest (package registry) |
| Config | TOML (serde) |

---

## Performance

Measured on JP Core IG v1.2.0 (275 resources, 73 examples, 20 pages):

| Build | Time |
|-------|------|
| debug | ~22s |
| **release** | **~4s** |

| Step | Time (release) |
|------|---------------|
| Load project | 0.06s |
| Resolve packages | <0.01s (cached) |
| Snapshot generation | 1.7s |
| Terminology expansion | 0.9s |
| Validation | <0.01s |
| HTML rendering | 0.4s |
| Packaging (.tgz) | 0.3s |

---

## Development

```bash
# Run tests
cargo test

# Build and run (debug)
cargo run -- build path/to/ig

# Run with debug logging
RUST_LOG=debug cargo run -- build path/to/ig

# Release build
cargo build --release
```

---

## Limitations

- Snapshot generation is simplified (no full slicing expansion or recursive element unrolling)
- No FHIRPath evaluation
- No tx.fhir.org remote terminology server integration (local expansion only)
- No CapabilityStatement generation
- FHIR R4 only (no R5 support yet)

---

## Roadmap

- [ ] Full snapshot generation (recursive datatype expansion, slicing)
- [ ] tx.fhir.org integration with SQLite cache
- [ ] FHIRPath evaluation (sazare-fhirpath crate)
- [ ] CapabilityStatement auto-generation
- [ ] Incremental builds (only rebuild changed resources)
- [ ] FHIR R5 support

---

## License

Licensed under the [Apache License, Version 2.0](LICENSE).

---

## Japanese / 日本語

<details>
<summary>日本語ドキュメント</summary>

### 概要

**sazare-ig** は Rust で書かれた軽量な FHIR Implementation Guide ビルドツールです。SUSHI (FSH) の出力から、公開可能な HTML を数秒で生成します。Java ベースの IG Publisher の代替として、高速かつシンプルなビルドパイプラインを提供します。

### 主な機能

- FHIR R4 対応（StructureDefinition, ValueSet, CodeSystem, SearchParameter, Extension, Example）
- SUSHI の `fsh-generated/resources/` 出力をそのまま処理
- スナップショット生成（differential → snapshot マージ、データ型展開）
- 用語サービス（ローカル CodeSystem/ValueSet 展開、バインディング検証）
- リソースバリデーション
- モダンな HTML レンダリング（CSS ツリー階層、リンク付きパス・型表示）
- FHIR npm パッケージ (.tgz) 生成
- 全ラベル・メッセージの多言語化対応（`sazare-ig.toml`）
- カスタム CSS 注入によるテーマ変更

### クイックスタート

```bash
git clone https://github.com/user/sazare-ig.git
cd sazare-ig
cargo build --release

# SUSHI でコンパイル後
./target/release/sazare-ig build your-ig-project/
open your-ig-project/output/index.html
```

### 設定

プロジェクトルートに `sazare-ig.toml` を作成して、ラベルやメッセージを日本語化できます:

```toml
[style]
css = "custom.css"

[labels]
home = "ホーム"
artifacts = "成果物一覧"
profiles = "プロファイル"
extensions = "拡張"
valuesets = "バリューセット"
codesystems = "コードシステム"
searchparameters = "検索パラメータ"
examples = "例"
snapshot = "スナップショット"
differential = "差分"
# ...

[messages]
required_field = "必須フィールド '{field}' がありません"
# ...
```

### パフォーマンス

JP Core IG v1.2.0（275リソース、73例、20ページ）のビルド:

- **release ビルド: 約4秒**
- IG Publisher（Java）: 数分

### パイプライン

各ステップは独立したサブコマンドとして実行可能です:

```bash
sazare-ig build <dir>        # 全パイプライン実行
sazare-ig resolve <dir>      # パッケージ依存解決
sazare-ig snapshot <dir>     # スナップショット生成
sazare-ig validate <dir>     # バリデーション
sazare-ig render <dir>       # HTML レンダリング
sazare-ig package <dir>      # .tgz パッケージング
```

</details>
