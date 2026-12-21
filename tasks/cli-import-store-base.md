# CLI `mekiki import` の画像ストアが CWD 基準

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 提案** — 種別: 使い勝手 / 優先度: 低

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
