# MCP `save_script` がドライブ相対名で base の外に書ける

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 完了（2026-12-21）** — 種別: セキュリティ / 優先度: 高（修正は小さい）
- 結果: `:` と予約デバイス名を拒否し、join 後の親が base と一致することを確認するようにした（コミット「Refuse drive-relative and device names in save_script」）

## 結果

決定: 予約名の拒否も含める。

- `script_file_name`（`crates/mcp/src/server.rs`）に判定を切り出し、`:` を含む名前を拒否（ドライブ相対・ADS）
- 予約デバイス名を拒否: 最初の `.` より前の stem（末尾空白は除く）が大文字小文字を問わず
  `CON` `PRN` `AUX` `NUL` `CONIN$` `CONOUT$` `COM1-9` `LPT1-9` `COM¹²³` `LPT¹²³` のとき
- `script_path` で join 後の `parent()` が `engine.base()` と一致しなければ拒否（判定漏れへの保険）
- 末尾の `.`・空白は対応不要と判断: 名前は trim され、最終ファイル名は必ず `.rhai` で終わるため
- テスト: `server.rs` に単体テスト 3 本、`protocol.rs` の `save_script_refuses_to_escape_the_base_directory`
  に `C:evil` `a:b` `x.rhai:ads` `CON` `nul.rhai` と、同じサーバーで通常名が保存され base に余計な `.rhai` が無いことを追加
- ドキュメント: `docs/mcp-reference.md` の save_script の説明、`SaveScriptArgs.name` のスキーマ説明。
  `AGENTS.md` §9 の「refuses anything containing a path」はドライブ相対名もパスなので現状のままで正しい
- 修正前のコードで MCP 経由の再現（C: のカレントディレクトリへの書き込み）は、base 外に書くため実施していない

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
