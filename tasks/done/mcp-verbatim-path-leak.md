# MCP のツール結果に `\\?\` 付きのパスが漏れる

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 完了（2026-12-21）** — 種別: 表示・使い勝手 / 優先度: 低
- 結果: 入口で直した。`--base` を `canonicalize` ではなく `std::path::absolute` で解決する（コミット「Show the MCP base without the \\?\ prefix」）

## 結果

決定: `absolute` 化（入口で直す）。

- `crates/mcp/src/main.rs` の base 解決を `create_dir_all` → `std::path::absolute` に変更。
  `.`・`..` は従来どおり畳まれ、`\\?\` は付かない。CLI の `script_base`（`crates/scripting/src/bin/mekiki.rs`）と同じ方針
- base を canonical なパスと比較している箇所が無いことを確認した:
  - `save_script` の `path.parent() == Some(base)` は base 自身に join した結果との比較なので形に依存しない
  - ノート・`capture_asset`（`AssetStore`）・診断ファイルの出力先は base に join するだけ
  - `launch` の許可リストは `--allow-launch` と要求パスを両方 `canonicalize` して比べており、base とは無関係。変更なし
- 長いパス: std が内部で長いパスを扱うため、base を verbatim にしておく必要は無い
- シンボリックリンク・8.3 短縮名は解決されなくなる（与えたとおりの形で表示される）。base の用途では問題なし
- `tray::base_display` は残した。`--base` に `\\?\` 付きで渡された場合、`absolute` はそのまま返すため、
  トレイ表示ではまだ除去が要る。コメントだけ更新
- `--base` が作れない場合は従来どおり `cannot create …` で終了コード 2（`absolute` の前で失敗する）
- テスト（`crates/mcp/tests/protocol.rs`）:
  - `save_script_writes_under_the_base_directory` に、結果に `\\?\` が無く base からのパスがそのまま入ることを追加
  - `note_errors_show_the_base_without_a_verbatim_prefix`: ノートの読み込みエラーのパス表示
  - `an_uncreatable_base_fails_startup_cleanly`: 作れない base で終了コード 2・stdout 空・`cannot create`
  - 前 2 本は `canonicalize` に戻すと失敗することを確認した
- `server.rs` の単体テスト `a_drive_relative_name_would_have_replaced_the_base` の base 例を verbatim でない形に
- ドキュメント: `docs/`・`AGENTS.md` に `--base` の canonical 化や verbatim 形に触れた記述は無く、変更なし
- 未確認: 実デスクトップでの `run_script`/`click` 失敗時の `diagnostic files:` 表示（デスクトップに触れるため。
  出力先は同じ base から作るので同じく `\\?\` は付かない）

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
