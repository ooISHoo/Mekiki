# MCP のツール結果に `\\?\` 付きのパスが漏れる

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 提案** — 種別: 表示・使い勝手 / 優先度: 低

## 現状

MCP は `--base` を `canonicalize()` する（`crates/mcp/src/main.rs:310-312`）。Windows では
`\\?\D:\…` という verbatim 形になり、base から作るパスはすべてこの形になる。

- トレイの表示だけは `base_display`（`crates/mcp/src/tray.rs:99-112`）で除去している
- それ以外はそのまま出る:
  - `save_script` の結果 `saved to \\?\D:\…`（`crates/mcp/src/server.rs:1144-1147`）
  - `run_script` / `click` / `hover` の失敗メッセージ中の `diagnostic files: \\?\D:\…\.mekiki\artifacts\…`
  - ノートの I/O エラー（`crates/mcp/src/notes.rs:200-226`）
  - 起動ログ（`main.rs:108`）

エージェントや人間がこのパスをコピーして他のツールに渡すと、`\\?\` を扱えないツールで失敗する。
verbatim パスは `/` を区切りとして扱わない点も紛らわしい。

## 案

- `canonicalize` の代わりに `std::path::absolute` を使う（`\\?\` が付かない。シンボリックリンクは
  解決しないが、base の用途では不要）。ただし存在確認とリンク解決が無くなる影響を確認する
- または `tray::base_display` 相当の関数を共通化し、利用者に見せるパス表示を全部それに通す
- 長いパス（260 文字超）で verbatim が必要になるケースが無いか確認する

## touchpoints

- `crates/mcp/src/main.rs` の base 解決
- `tray.rs` の `base_display` の共通化
- `crates/mcp/tests/protocol.rs` の `save_script` 系テストで表示形を確認

## 決めてもらうこと

- `absolute` 化（入口で直す）か、表示関数で直すか
