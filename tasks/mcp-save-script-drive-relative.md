# MCP `save_script` がドライブ相対名で base の外に書ける

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 提案** — 種別: セキュリティ / 優先度: 高（修正は小さい）

## 現状

`script_path`（`crates/mcp/src/server.rs:1275-1292`）は名前に `/` `\` `..` が含まれるものだけを拒否し、
残りを `self.engine.base().join(file)` に渡す。

Windows の `Path::join` は、prefix あり・root なしのパス（ドライブ相対、`C:foo`）を渡されると
base を丸ごと置き換える。std 単体で確認済み（2026-12-21、rustc 1.98.1）:

```
\\?\D:\b + C:evil.rhai => C:evil.rhai
\\?\D:\b + a:b.rhai    => a:b.rhai
```

したがって `save_script { name: "C:evil" }` は base 内ではなく **C: ドライブのカレントディレクトリ**に
`evil.rhai` を書く。`docs/mcp-reference.md:93`「rejects path separators and traversal」・
`:140`「base-directory confinement for saved scripts」の約束が破れている。
同じ判定は NTFS 代替データストリーム（`name.rhai:stream`）も通す。

MCP 経由での end-to-end の再現は未実施（`script_path` の判定は上の std の挙動に直結するので、ほぼ確実）。

## 案

- `:` を含む名前を拒否する（ドライブ相対と ADS の両方が塞がる）
- 念のため、join 後のパスの親が base と一致することも確認する（将来の判定漏れへの保険）
- Windows の予約名（`CON`, `NUL`, `COM1` …）も拒否するか検討

## touchpoints

- `crates/mcp/src/server.rs` `script_path`
- `crates/mcp/tests/protocol.rs:541-555` `save_script_refuses_to_escape_the_base_directory` に
  `C:evil`, `a:b`, `x.rhai:ads` を追加
- `docs/mcp-reference.md:93` の説明に「`:` も拒否」を追記

## 決めてもらうこと

- 予約名の拒否まで含めるか
