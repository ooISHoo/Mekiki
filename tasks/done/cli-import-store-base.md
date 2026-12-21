# CLI `mekiki import` の画像ストアが CWD 基準

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 完了（2026-12-21）** — 種別: 使い勝手 / 優先度: 低

## 結果

`--base` を採った（MCP サーバーと同じオプション名。`--for` は入れない）。

- `mekiki import [--base <dir>] <image>...`（`crates/scripting/src/bin/mekiki.rs`）。
  既定は従来どおりカレントディレクトリ。`--base` は引数のどこに置いてもよく、1 回だけ
- ストアだけが `--base` に従う。取り込む画像のパスはカレントディレクトリ基準のまま
- base は `std::path::absolute` で絶対化するので、`store:` の表示も絶対パス（`\\?\` は付かない）
- base は既存のディレクトリでなければエラー（打ち間違いで誰も読まない場所にストアを作らない）。
  値の無い `--base`、2 回目の `--base`、未知の `--` オプション、画像なしもエラー
- `--help`・モジュール冒頭のコメントに、import のストアの場所と「スクリプトのフォルダを `--base` に渡す」ことを明記
- `docs/script-guide.ja.md` の「画像ファイルの置き場所」に一項追加（英語版にも 2026-12-21 に反映済み）
- テスト: 引数解析（`--base` の有無・位置、値なし、重複、画像なし、未知オプション）と、
  一時 base への取り込みが `<base>/.mekiki/images` に入ること（同ファイルの `mod tests`）

以下は起票時の内容。

---

## 現状

`mekiki import <image>...`（`crates/scripting/src/bin/mekiki.rs:135-148`）は
`AssetStore::new(".")` を使うので、画像は `<CWD>/.mekiki/images` に入る。

一方 `mekiki run sub/x.rhai` の base は `sub`（スクリプトの場所）で、`image:sha256:…` は
`sub/.mekiki/images` から読む。つまり `import` で得た参照をスクリプトで使うには、
**スクリプトのあるディレクトリで `import` を実行しなければならない**。
`--help`（`mekiki.rs:69-72`）は「base はスクリプトのある場所」と言っているが、`import` はこれに従っていない。

出力も `store: .\.mekiki\images` と相対表示で、どこに入ったかが分かりにくい。

## 案

- `mekiki import [--base <dir>] <image>...` を足す（既定は CWD のまま、互換）
- または `--for <script.rhai>` でスクリプトの場所を base にする
- いずれにしても `store:` の表示は `std::path::absolute` で絶対パスにする
- `--help` に「import のストアは実行した場所（または `--base`）」と明記

## 決めてもらうこと

- `--base` と `--for` のどちらにするか（両方は要らない）
