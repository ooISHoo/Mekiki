# スケールヒントが失敗診断の書き込み成功に依存している

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 完了（2026-12-21）** — 種別: 挙動 / 優先度: 中

## 結果

ヒント計算を診断ファイルの書き込みから切り離し、画像ターゲットの失敗では**常に**計算する（設定は設けない）。

- `Mekiki::diagnose_failure`（`crates/core/src/lib.rs`）が 1 回キャプチャし、スケール探索
  （`probe_scales`）→ ヒント → ファイル書き込み（`write_failure_files`、`artifact_dir` があるときだけ）の順に行う。
  `find_failed` はこれを呼ぶだけになった
- 設定にしなかった理由: CLI / MCP / IDE はどれも診断を有効にしているので、実ホストでは
  もともとこのコストを払っていた。新たに払うのは `artifact_dir: None` の利用者（テスト等）だけで、
  それも失敗時に一度だけ
- ディレクトリが作れない・書けない場合も、ヒントは出る。テキスト / `ui:` ターゲットで
  `artifact_dir` も無いときはキャプチャ自体を省く
- テスト: `not_found_message_names_the_scale_even_without_diagnostic_files`（`crates/scripting/tests/script.rs`）
- `docs/architecture/matching.md` の記述を更新

以下は起票時の内容。

---

## 現状

`find_failed`（`crates/core/src/act.rs:1178-1200`）は

```rust
let artifacts = self.write_failure_artifacts(target);
let scale_hint = artifacts.as_ref().and_then(|a| a.passing_scale(required));
```

となっていて、「別スケールなら通った」というヒントは診断ファイルを書けたときにしか出ない。
`FindFailed.scale_hint` の doc（`crates/core/src/lib.rs:210-213`）も
「artifact directory が設定されているときだけ」と書いている。

その結果、次の場合はヒントが**黙って**消える:

- `artifact_dir: None`（テスト、`wait_bench` など）
- ディレクトリが作れない（読み取り専用の場所。`write_failure_artifacts` は警告ログだけ出して `None` を返す、
  `lib.rs:1055-1060`。リリース版 IDE はコンソールが無いのでログも見えない）

ヒントは「`.scale(2.00)` を付けよ」とスクリプトの直し方を教える情報で、診断ファイルとは独立した価値がある。

## 案

- スケールの再探索（`passing_scale` 相当）を診断ファイルの書き込みから切り離し、
  `find_failed` で常に（画像ターゲットのときだけ）計算する
- コストが気になるなら、診断を書かないときも走らせるかを設定で選べるようにする（要計測）
- `docs/maintenance/scale-matching-findings.md` の計測値を参照して判断

## 依存・関連

- `artifacts-on-swallowed-miss.md`: 「診断を書かない解決」を作るときに同じ箇所を触る。順序を合わせる

## 決めてもらうこと

- ヒント計算を常時にするか、設定で選ぶか
