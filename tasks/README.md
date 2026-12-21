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
| （無し） | | | | |

## 一覧（done/）

| ファイル | 内容 | 結果 | 完了日 |
|---|---|---|---|
| [image-cache-stale-on-overwrite.md](done/image-cache-stale-on-overwrite.md) | 上書きした画像ファイルを古い絵のまま照合する（キャッシュがパスだけをキーにしている） | 見送り。主な用途は `Region.snapshot()` で代替 | 2026-12-21 |
| [region-snapshot-compare.md](done/region-snapshot-compare.md) | 領域のキャプチャ同士が一致するかを調べる API | 案 A: `Region.snapshot()` / `changed()` / `wait_change(ms)`（261fd13）。案 C は `image-cache-stale-on-overwrite.md` へ | 2026-12-21 |
| [save-path-redesign.md](done/save-path-redesign.md) | スクリプトの相対パス（`save()`・`import`・CLI の診断）を base 基準に統一 | 案 A を実装（3e4665b）。英語版ガイド・v0.0.2 のリリースノートも反映済み | 2026-12-21 |
| [scale-hint-artifact-coupling.md](done/scale-hint-artifact-coupling.md) | スケールヒントが診断ファイルの書き込み成功に依存していた | 切り離して常に計算（4a9db94） | 2026-12-21 |
| [mcp-save-script-drive-relative.md](done/mcp-save-script-drive-relative.md) | MCP `save_script` がドライブ相対名で base の外に書けた | `:`・予約デバイス名を拒否、親ディレクトリも検証（b1f446f） | 2026-12-21 |
| [artifacts-on-swallowed-miss.md](done/artifacts-on-swallowed-miss.md) | 見つからないのが答えの探索でも診断ファイルを書いていた | `Act::find_all` で診断を切る（2423d63）。掃除は `artifact-dir-retention.md` へ | 2026-12-21 |
| [mcp-verbatim-path-leak.md](done/mcp-verbatim-path-leak.md) | MCP のツール結果に `\\?\` 付きパスが漏れていた | `--base` を `std::path::absolute` で解決（13ed817） | 2026-12-21 |
| [cli-import-store-base.md](done/cli-import-store-base.md) | CLI `mekiki import` の画像ストアが CWD 基準だった | `mekiki import --base <dir>` を追加（e00e220） | 2026-12-21 |
| [ide-scriptdir-drive-root.md](done/ide-scriptdir-drive-root.md) | IDE の `scriptDir()` がドライブ直下・区切りなしで誤った base を返していた | `script-dir.js` に分離して修正、起動引数も絶対化（61a344c） | 2026-12-21 |
| [artifact-dir-retention.md](done/artifact-dir-retention.md) | 失敗診断ファイルが消されず溜まり続けていた | 直近 50 回分だけ残す `Settings::artifact_keep`（a459a66） | 2026-12-21 |
