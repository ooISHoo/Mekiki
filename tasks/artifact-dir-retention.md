# 失敗診断ファイルが消されず溜まり続ける

- 起票: 2026-12-21（`done/artifacts-on-swallowed-miss.md` から分離）
- 最終照合: 2026-12-21
- **ステータス: 提案** — 種別: ディスク使用 / 優先度: 低

## 現状

失敗診断（`*-screen.png`, `*-heatmap.png`, `*-annotated.png`, `*-candidates.txt`）は
失敗のたびに `artifact_dir` に書かれ（`write_failure_files`、`crates/core/src/lib.rs`）、消す処理はどこにも無い。

| ホスト | 置き場所 |
|---|---|
| CLI | `<スクリプトのフォルダ>/.mekiki/artifacts` |
| MCP | `<--base>/.mekiki/artifacts` |
| IDE | `%TEMP%/mekiki-artifacts` |

`artifacts-on-swallowed-miss`（完了）で「見つからないのが答え」の呼び出しは書かなくなったので、
溜まる速さは落ちた。それでも本当の失敗は毎回 4 ファイル（4K 画面なら数十 MB）書く。
MCP でエージェントが試行錯誤を繰り返す使い方では特に増える。
スクリーンショットには画面の内容がそのまま残るので、プライバシーの面でも長く残したくない。

## 案

- 書き込み時に古いものを間引く: 件数（例: 失敗 50 回分）か日数（例: 7 日）の上限を超えた分を削除
- `Settings` に上限を持たせ、ホストごとに既定を決める（IDE は temp なので緩くてよい）
- 削除対象は Mekiki が書いた名前の形（`{stem}-{epoch_ms}-*.{png,txt}`）に限る。
  利用者が置いた他のファイルは消さない

## 決めてもらうこと

- 件数上限か日数上限か（両方か）、既定値
- 自動削除を入れるか、`mekiki clean` のような明示コマンドにするか
