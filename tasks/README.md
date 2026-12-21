# tasks/

まだ実装していない変更の提案・作業メモを置く場所。
完了したものは `tasks/done/` に移す。

## 書き方

- 1 タスク 1 ファイル。ファイル名は内容を表す kebab-case（`save-path-redesign.md`）
- 冒頭に **起票日・最終照合日・ステータス** を書く
  - ステータス: `提案` → `着手` → `完了`（または `見送り`）
  - 最終照合日: 本文のファイル名・行番号・現状説明をコードと突き合わせた日
- 本文は「現状（根拠つき）→ 案 → touchpoints → 決めてもらうこと」の順を基本にする

## 完了したら

- **原則 `tasks/done/` へ移動する**（削除しない）。ファイル名はそのまま
- 移す前に冒頭のステータスを `完了`（または `見送り`）にし、完了日と、
  実際に入ったコミットや最終的に採った案を一行で追記する
- 恒久的に参照すべき設計判断や実測結果があれば、それは `docs/`
  （`docs/architecture/`, `docs/maintenance/`）にも書く。`done/` は経緯の記録であり、
  現行仕様の置き場ではない
- 下の一覧から外し、`done/` 側の一覧に移す

## 一覧（進行中・提案中）

| ファイル | 内容 | 種別 / 優先度 | ステータス | 最終照合 |
|---|---|---|---|---|
| [mcp-save-script-drive-relative.md](mcp-save-script-drive-relative.md) | MCP `save_script` が `C:evil` のような名前で base の外に書ける | セキュリティ / 高 | 提案 | 2026-12-21 |
| [artifacts-on-swallowed-miss.md](artifacts-on-swallowed-miss.md) | `find_all`・MCP `find`・IDE プレビューの空振りでも診断ファイルが書かれ、溜まり続ける | 挙動 / 中 | 提案 | 2026-12-21 |
| [scale-hint-artifact-coupling.md](scale-hint-artifact-coupling.md) | スケールヒントが診断ファイルの書き込み成功に依存している | 挙動 / 中 | 提案 | 2026-12-21 |
| [mcp-verbatim-path-leak.md](mcp-verbatim-path-leak.md) | MCP のツール結果に `\\?\` 付きパスが漏れる | 表示 / 低 | 提案 | 2026-12-21 |
| [cli-import-store-base.md](cli-import-store-base.md) | CLI `mekiki import` の画像ストアが CWD 基準 | 使い勝手 / 低 | 提案 | 2026-12-21 |
| [ide-scriptdir-drive-root.md](ide-scriptdir-drive-root.md) | IDE の `scriptDir()` がドライブ直下・区切りなしで誤った base を返す | バグ / 低 | 提案 | 2026-12-21 |

`artifacts-on-swallowed-miss` と `scale-hint-artifact-coupling` は同じ箇所（`find_failed`）を触るので、続けて扱う。

## 一覧（done/）

| ファイル | 内容 | 結果 | 完了日 |
|---|---|---|---|
| [save-path-redesign.md](done/save-path-redesign.md) | スクリプトの相対パス（`save()`・`import`・CLI の診断）を base 基準に統一 | 案 A を実装（3e4665b）。残: 英語版ガイドの翻訳、リリースノート | 2026-12-21 |
