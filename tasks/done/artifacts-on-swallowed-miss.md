# 拾われる miss でも失敗診断が書かれ、消されない

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 完了（2026-12-21）** — 種別: 挙動・ディスク使用 / 優先度: 中

## 結果

「見つからないのが答え」の探索では失敗診断（スケール探索・診断ファイル）を一切行わない。

- core に `Act::find_all()` を追加: `resolve_all` と同じく待つが、時間内に見つからなければ空の `Vec`
  を返し、診断はしない。内部では `Mekiki::quietly` が診断を一時的に切る（`Mekiki.diagnose` フラグ）
- core の `Mekiki::exists(region, pattern, timeout)` も同じく診断しない（起票時に漏れていた 5 か所目）
- 呼び出し元を切り替え: Rhai `find_all`（`crates/scripting/src/lib.rs`）、MCP `find`（`crates/mcp/src/engine.rs`）、
  IDE のマッチプレビュー（`ide/src-tauri/src/engine.rs`）
- `Act::exists` / Rhai `exists()` は 1 回見るだけで、もともと診断を書かない（要確認だった点）
- 失敗するアクション（`click` など）と `expect` 系は従来どおり書く
- テスト: `find_all_miss_writes_no_diagnostic_files`（`crates/scripting/tests/script.rs`）
- API 契約の `find_all`（global / region）の details に「診断を書かない」を追記

見送り: 古い診断ファイルの掃除は別チケット `artifact-dir-retention.md` に分けた。

以下は起票時の内容。

---

## 現状

「見つからない」を正常系（空配列）として扱う呼び出しでも、その前に
`find_failed`（`crates/core/src/act.rs:1178-1200`）が `write_failure_artifacts`
（`crates/core/src/lib.rs:1053-1195`）を呼び、screen / heatmap / annotated / candidates の
4 ファイルを書いている。

| 呼び出し元 | 根拠 | 書かれる先 |
|---|---|---|
| Rhai `find_all` | `crates/scripting/src/lib.rs:1020-1032` | ホストの `artifact_dir` |
| MCP `find` ツール | `crates/mcp/src/engine.rs:742-746` | `<base>/.mekiki/artifacts` |
| IDE マッチプレビュー | `ide/src-tauri/src/engine.rs:616-620` | `%TEMP%/mekiki-artifacts` |

いずれもパスは捨てられて誰にも報告されない。`while !t.exists() { … }` 型のポーリングや、
エージェントが `find` で探索を繰り返す使い方では、見られない画像が溜まり続ける。
診断ファイルを消す処理はどこにも無い。

`exists()` も同じ経路か未確認（要確認）。

## 案

- core に「診断を書かない解決」（例: `resolve_all_quiet()`、または `Target` 側のフラグ）を足し、
  NotFound を正常系にする呼び出し元はそれを使う
- 書くかどうかの判断は呼び出し元が持つ（core は「失敗＝エラーとして表に出るもの」にだけ書く）
- 別途、`artifact_dir` の古いファイルを掃除する方針（件数・日数上限）も検討

## 依存・関連

- `scale-hint-artifact-coupling.md`: スケールヒントの計算が診断の書き込みに乗っているので、
  「書かない解決」を作るときはヒントの計算を切り離すかどうかも同時に決める

## 決めてもらうこと

- 掃除（上限・自動削除）まで今回やるか
