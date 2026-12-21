# スクリプトが触るファイルの相対パス基点を base に揃える

- 起票: 2026-12-21（初版は軽い調査による叩き台）
- 改訂: 2026-12-21 — 全ホスト（CLI / MCP / IDE）のパス解決・ドキュメント・テストを棚卸しし直して全面改稿
- **ステータス: 完了（2026-12-21）** — 案 A を採用して実装。コミット 3e4665b「Resolve relative paths in scripts against the script's base」

## 結果

§6 の判断: 1 = 案 A、2 = CLI の診断は `<base>/.mekiki/artifacts`、3 = `save()` の書き込み先は制限しない（推奨どおり）、
4 = §5 の別件は全部起票（`tasks/` の 6 本）。

実装したもの:

- `save()`: base 基準で解決、親フォルダ作成、ドライブ相対・ルート相対は拒否、エラーに解決後のパス
  （`resolve_from_base`、`crates/scripting/src/lib.rs`）。区切りは `\` に揃える（`join` だと `/` が混ざる）
- `import`: `from_runtime` で `FileModuleResolver::new_with_path(base)`
- CLI: base を `std::path::absolute` で絶対化、`run` / `eval` の診断を `<base>/.mekiki/artifacts` に、`--help` 更新
- 契約: `region.save` の details / errors、ガイド「Files and paths」を追加して再生成
- ドキュメント: `docs/script-guide.ja.md`（相対パスの基点・診断の置き場所）、`docs/mcp-reference.md`（`--base`）、
  `AGENTS.md` §9、IDE ツールバー表記「作業ディレクトリ」→「基点フォルダ」
- テスト: `crates/scripting/tests/script.rs` に save / import 5 本、`mekiki.rs` に base と診断置き場所 4 本

検証: `cargo test --workspace` 全通過、`cargo clippy --workspace --all-targets` 警告なし、`cargo fmt --check`、
`mekiki-api-gen --check`、IDE の `npm test`。実機で別ディレクトリから `mekiki run ../proj/demo.rhai` を実行し、
`import` が `proj/helpers.rhai` を読み、`save` が `proj/shots/` に書くことを確認。

残作業（人間の判断待ち）:

- ~~`docs/script-guide.md`（英語版）への反映~~ — 2026-12-21 に反映済み（日英の運用ルール変更に合わせて）
- ~~次回リリースの draft release 本文に挙動変更を明記（`save()` / `import` / CLI 診断の置き場所）~~ — 2026-12-21 に v0.0.2 の draft release 本文（"Upgrading from 0.0.1"）に記載済み

以下は実装前の調査と提案（記録として残す）。

---

## 0. 要約

スクリプトは **画像を base 基準で読む**のに、**`save()` と `import` は
プロセス CWD 基準**、**失敗診断はホストごとにばらばら**（CLI だけ CWD）。
CLI は「起動場所で挙動が変わらないように」と base をスクリプトの場所にしている
（`crates/scripting/src/bin/mekiki.rs:80-82`）のに、その意図が読み側にしか効いていない。

提案は「**スクリプトから見える相対パスはすべて base 基準**」の 1 ルールに揃えること。
対象は `save()`・`import`・CLI の失敗診断の 3 点で、変更はすべて scripting 層と CLI に閉じる
（core と MCP/IDE のホスト設定は触らない）。

初版からの主な訂正:

- `import` も CWD 基準だった（初版は見落とし）
- IDE の未保存スクリプトの base は `"."` ではなく **Documents**
- MCP / IDE は `ScriptHost::with_settings` を通らない（`from_runtime` を使う）ので、
  初版の「`with_settings` で artifact_dir を絶対化」は CLI にしか効かない
- 「リリース前の今が変え時」は誤り。**v0.0.1 はタグ付け・push 済み**。根拠は
  README の「スクリプト API と MCP インターフェースは予告なく変更される」に置き換える
- CLI の失敗診断を単純に base 相対にすると、`.gitignore` 外の `examples/mekiki-artifacts/` や
  書き込み不可のインストール先に出る。置き場所は `<base>/.mekiki/artifacts` に揃えるのがよい

## 1. 現状（根拠つき）

### 1.1 base はホストごとに決まる

| ホスト | base | 形 | 根拠 |
|---|---|---|---|
| CLI `run` | スクリプトの親ディレクトリ（入力のまま、bare 名なら `"."`） | **相対のことがある** | `mekiki.rs:80-87` |
| CLI `eval` | `"."` | 相対 | `mekiki.rs:95` |
| CLI `import` | `"."`（ストアは `<CWD>/.mekiki/images`） | 相対 | `mekiki.rs:107` |
| MCP | `--base` を `create_dir_all` + `canonicalize` | 絶対（`\\?\` 付き） | `crates/mcp/src/main.rs:307-312` |
| IDE 保存済み | スクリプトのフォルダ（`scriptDir()`） | 絶対（ダイアログ由来） | `ide/src/main.js:318-327` |
| IDE 未保存 | `default_base_dir` = Documents → home → CWD | 絶対 | `ide/src-tauri/src/lib.rs:310-325`, `main.js:1399-1403` |
| IDE コマンドライン引数 | 引数の親（入力のまま） | 相対のことがある | `lib.rs:349-369` |

`AssetStore::new` は base を加工せず保持する（`crates/scripting/src/assets.rs:79-91`）。
どのホストも `set_current_dir` を呼ばないので、CWD は起動したものに任される。
MCP クライアントがサーバーをどの CWD で起動するかは未確認で、エージェントからも見えない。

### 1.2 スクリプトがファイルに触る経路は 4 つ

| 経路 | 読/書 | 基点 | 親ディレクトリ作成 | 報告されるパス |
|---|---|---|---|---|
| 画像ロケータ（`"ok.png"`, `image:`） | 読 | **base**（`sha256:` は `<base>/.mekiki/images`） | — | 探したパス（base が相対なら相対） |
| `region.save(path)` | 書 | **プロセス CWD**（全ホスト） | **しない** | スクリプトに書いた文字列そのまま |
| `import "x" as m;` | 読 | **プロセス CWD**（全ホスト） | — | — |
| 失敗診断 | 書 | ホスト依存（下表） | する | `artifact_dir` をそのまま表示 |

- `save`: `crates/scripting/src/lib.rs:622-633` が `Path::new(path)` を素通しで
  `artifacts::save_frame`（`crates/core/src/artifacts.rs:75-83`、親ディレクトリは作らない）に渡す。
  エラーは `cannot save '{path}': …` で、実際に書こうとした場所が分からない
- `import`: `ScriptHost::from_runtime` が `Engine::new()`（`lib.rs:75`）を使い、Rhai 1.25.1 は
  既定で base_path なしの `FileModuleResolver` を入れる。`run_file` もソース文字列で
  実行する（`lib.rs:178-183`）ので、Rhai が使う「ソースファイルの親」もない。結果として
  `mekiki run dir/a.rhai` でも `import "lib"` は `<CWD>/lib.rhai` を読む。
  リポジトリ内で `import` を使う・説明する箇所は無い
- `set_*` 系の Rhai 設定関数でパスを変えられるものは無い（`lib.rs:490-543`）
- clipboard / read_text / list_ui / read_value はファイルに触らない

### 1.3 失敗診断の置き場所

| ホスト | `artifact_dir` | 根拠と理由（コードコメント） |
|---|---|---|
| CLI `run` / `eval`（`ScriptHost::new` → `Settings::default`） | **相対 `mekiki-artifacts` = CWD 基準** | `crates/core/src/lib.rs:175`。理由の記述なし |
| core を直接使う examples・`mekiki capture`（`Mekiki::new()`） | 同上 | リポジトリ直下の `/mekiki-artifacts/`（26 ファイル、`.gitignore:9`）はこれ |
| MCP | `<base>/.mekiki/artifacts`（絶対） | `crates/mcp/src/engine.rs:539-549`「エージェントの次の試行の証拠。見つけられないと同じ壊れたスクリプトをまた書く」 |
| IDE | `%TEMP%/mekiki-artifacts`（絶対） | `ide/src-tauri/src/engine.rs:298-305`「編集中のディレクトリを書き換えないよう temp に置く」 |

ユーザー向けドキュメントは失敗診断の置き場所をどこにも書いていない
（メッセージ例 `diagnostic files: …` のみ。`docs/script-guide.ja.md:321,327`、`AGENTS.md:270`）。

### 1.4 約束していること・テスト

- `api/rhai-api.toml:651`（`region.save`）: 「A relative path resolves against the process
  working directory.」— 現状どおりの記述。v0.0.1 にも入っている。生成物
  `api/generated/rhai-api.md:461` と `ide/src/mekiki-api.generated.json:1104` は
  MCP バイナリに `include_str!` される（`crates/mcp/src/server.rs:103-104`）
- 画像は base 基準、と `AGENTS.md:190`、`docs/architecture/rhai-api.md:127-128`、
  `docs/script-guide.ja.md:107-112` が明言している。CLI の `--help` も
  「スクリプトの base はスクリプトのある場所」（`mekiki.rs:68-69`）
- IDE のツールバーは base を「作業ディレクトリ / Working Directory」と表示している
  （`ide/src/i18n/ja.js:25-26`, `en.js:24-25`）。API 契約の「process working directory」と同じ言葉で別物を指している
- `save()` を使う `.rhai` はリポジトリに無い（`examples/` の 3 本は「ファイルを書かない」と
  明記、`examples/README.md:3-5`）。用例はガイドの `win.save("evidence.png")` /
  `win.save("shot.png")` だけ
- **`save()`・`import`・CWD 依存を検証するテストは一本も無い**。どのテストも
  `set_current_dir` しない。挙動変更で壊れるテストも無い
- 互換性の約束は `README.md:27` / `README.ja.md:27`「開発初期段階。スクリプト API と
  MCP インターフェースは予告なく変更される」

## 2. 案

### 案 A（推奨）: 「スクリプトから見える相対パスは base 基準」に統一する

ルール: **スクリプトに書く相対パスは、読み書きとも base を基点に解決する。
絶対パスはそのまま使う。** base はホストが決める（CLI=スクリプトの場所、MCP=`--base`、
IDE=スクリプトのフォルダ / 未保存なら Documents）。

#### A-1. `region.save(path)`

- 相対パスを `rt.assets.base().join(path)` で解決する（`AssetStore::base()` は既存、
  `assets.rs:89`）。画像の解決（`assets.rs:143`）と同じ式なので、MCP の `\\?\` base 上の
  振る舞いも画像と揃う
- **ドライブ相対（`C:shot.png` のような prefix あり・root なし）は拒否する**。
  `Path::join` は prefix 付きのパスで base を丸ごと置き換え、その結果は
  「C: ドライブのカレント」という見えない場所になるため
- 親ディレクトリを `create_dir_all` する（`save("shots/p001.png")` を素直に通す）
- エラー文に**解決後のパス**を出す（`cannot save '{path}' (resolved to …): …`）
- `..` や base 外への書き込みは制限しない（画像の読みも制限していない。§5 参照）

#### A-2. Rhai `import`

- `ScriptHost::from_runtime` で `FileModuleResolver::new_with_path(base)` を設定する。
  `from_runtime` は CLI / MCP / IDE / テストの全ホストが通る唯一の入口なので、ここ一か所で済む
- 誰も使っていない機能なので実害は小さいが、`save()` だけ直して `import` を
  CWD 基準に残すと「相対は base」というルールに例外が残る。同時に直す
- MCP `check_script` は別の `Engine::new()` で compile するだけ（`crates/mcp/src/engine.rs:907-912`）。
  import は実行時解決なので影響なし

#### A-3. CLI の失敗診断

- CLI `run` / `eval` の `artifact_dir` を **`<base>/.mekiki/artifacts`** にする（MCP と同じ形）。
  MCP / IDE と同じく**ホストが明示的に設定する**形にし、`mekiki.rs` で
  `ScriptHost::with_settings(base, Settings { artifact_dir: …, ..Default::default() })` を呼ぶ
- 単に「相対 `mekiki-artifacts` を base で解決」にしない理由:
  - `examples/mekiki-artifacts/` が `.gitignore` 外に出る。`<base>/.mekiki/` なら
    既存の `/examples/**/.mekiki/`（`.gitignore:23-24`）で無視される
  - 画像ストア（`.mekiki/images`）・MCP の診断（`.mekiki/artifacts`）と同じ「生成物は `.mekiki/` 配下」に揃う
- core の `Settings::default()`（相対 `mekiki-artifacts`）は**変えない**。core は base を知らない設計で、
  core を直接使う examples と `mekiki capture` はスクリプト base を持たない
- IDE の temp 置き場も**変えない**（「編集中ディレクトリを汚さない」という既存判断を尊重）

#### A-4. CLI の base を絶対化する

- `mekiki run` の base を `std::path::absolute()` で絶対化する（`canonicalize` だと
  `\\?\` が付き、存在しないと失敗する）。解決結果は同じで、エラーや
  `diagnostic files:` に出るパスが CWD に依存しない絶対パスになる
- `eval` は `"."` のまま（直感どおり CWD 基準）。ただし A-3 により診断は `./.mekiki/artifacts` に出る

#### 案 A の影響

| 誰に | 何が変わるか |
|---|---|
| CLI で `save("x.png")` を CWD 前提で使っていた人 | 出力先がスクリプトの隣に移る（スクリプトと同じ場所で実行していれば変化なし） |
| CLI の失敗診断を `./mekiki-artifacts/` で見ていた人 | `<スクリプトの場所>/.mekiki/artifacts/` に移る。メッセージに絶対パスが出る |
| MCP のエージェント | `save()` の出力が「サーバーの見えない CWD」から `--base` 配下に移る。**純粋な改善** |
| IDE | `save()` の出力が「IDE プロセスの CWD（未確認。インストール版は書き込み不可の場所の可能性）」からスクリプトの隣 / Documents に移る |
| `import` 利用者 | リポジトリ内には居ない |

### 案 B（非推奨・比較用）: `script_dir()` を足すだけ

互換だが非対称は残り、書き手は毎回 `script_dir() + "/x.png"` と書く。案 A を採るなら併設しない。

### 案 C（非推奨・比較用）: `save()` だけ直す

最小変更だが `import` と CLI の診断に CWD 依存が残り、「相対は base」と言い切れない。
A-2 と A-3 は小さいので、分ける利点が薄い。

## 3. 実装時の touchpoints（案 A）

コード:

- `crates/scripting/src/lib.rs:622-633` `save` — base 解決、ドライブ相対の拒否、親ディレクトリ作成、エラー文
- `crates/scripting/src/lib.rs:73` `from_runtime` — `FileModuleResolver::new_with_path(base)`
- `crates/scripting/src/bin/mekiki.rs:74-101` — base の絶対化、`with_settings` で `artifact_dir` を明示
- `mekiki.rs:68-69` の `--help` に「save / import / 診断も base 基準」を一文

契約・ドキュメント:

- `api/rhai-api.toml:651` `region.save` の details を差し替え（base 基準、親作成、絶対パス可）→
  `cargo run -p mekiki-api-gen`（CI の `--check` が `ci.yml:33` で差分を検出する）。MCP は `include_str!` なので再ビルド
- `api/rhai-api.toml` に `import` の解決基点を書く場所があれば追記（無ければガイドだけ）
- `docs/script-guide.ja.md`（マスター）に「相対パスは base 基準」と失敗診断の置き場所
  （CLI/MCP: `<base>/.mekiki/artifacts`、IDE: temp）を追記。`docs/script-guide.md` は
  **日本語版が人間に確定されてから訳す**（`docs/README.md:49-52` のルール）
- `docs/mcp-reference.md:24` と `AGENTS.md:366-368`（§9）の base の説明に
  `save()` 出力と `.mekiki/artifacts` を追加
- IDE の「作業ディレクトリ」表記（`ide/src/i18n/ja.js:25-26`, `en.js:24-25`）を
  「ベースディレクトリ」等に改める。プロセス CWD と混同させない
- リリースノート: CHANGELOG ファイルは無い。`docs/release-checklist.md:70` は
  「update the changelog」、`release.yml` は `generate_release_notes: true` の draft。
  **挙動変更は draft release の本文に手で明記**する

テスト（`crates/scripting/tests/script.rs` の既存フィクスチャ＝temp の base で足りる）:

- `save("sub/x.png")` が `<base>/sub/x.png` に書かれ、親が作られる。
  cargo test の CWD はクレートディレクトリで base（temp）と必ず違うので、
  `set_current_dir`（プロセス全体に効き並列テストを壊す）を使わずに CWD 非依存を検証できる
- `save` の絶対パスはそのまま、ドライブ相対は拒否
- `import "lib" as m;` が `<base>/lib.rhai` を読む
- CLI の診断場所は `mekiki.rs` 内の小関数に切り出して単体テストする

## 4. 進め方（コミット単位の目安）

1. `save()`（A-1）+ テスト + `rhai-api.toml` + 再生成
2. `import`（A-2）+ テスト
3. CLI（A-3, A-4）+ `--help`
4. ドキュメント（ja ガイド、mcp-reference、AGENTS.md、IDE 表記）、リリースノート下書き

1〜3 は互いに独立。4 は 1〜3 の後。

## 5. スコープ外（調査で見つかった別件）

案 A とは独立。必要ならそれぞれ別タスクにする。

1. **MCP `save_script` がドライブ相対名を通す可能性（セキュリティ）**。
   `script_path`（`crates/mcp/src/server.rs:1275-1292`）は `/` `\` `..` だけを拒否するので、
   `C:evil` は通り、`base.join("C:evil.rhai")` は std の規則で base を置き換えて
   C: ドライブのカレントに書く。NTFS 代替データストリーム（`name:stream`）も拒否していない。
   **`:` を拒否すれば両方塞がる**。実機での再現は未確認（std の `PathBuf::push` の仕様からの推論）
2. **拾われない miss でも失敗診断が書かれ、消されない**。Rhai `find_all`（`lib.rs:1020-1032`）、
   MCP `find`（`crates/mcp/src/engine.rs:742-746`）、IDE のマッチプレビュー
   （`ide/src-tauri/src/engine.rs:616-620`）は NotFound を空配列に変えるが、その前に
   `find_failed`（`crates/core/src/act.rs:1178-1200`）が 4 ファイルを書いている。誰も見ないファイルが溜まり続ける
3. **スケールヒントが診断ファイルの書き込み成功に依存している**。`scale_hint` は
   `write_failure_artifacts` の戻り値から作られる（`act.rs:1185-1186`）ので、
   `artifact_dir: None` や書き込み不可の場所ではヒントも黙って消える
4. **MCP のツール結果に `\\?\` が漏れる**（`canonicalize` 由来。トレイ表示だけ除去している `tray.rs:99-112`）
5. **CLI `mekiki import` のストアが CWD 基準**（`mekiki.rs:103-116`）。`mekiki run sub/x.rhai` が読む
   `sub/.mekiki/images` に入れるには `sub/` で実行する必要がある。`--base` 引数を足すか、ドキュメントで明記
6. IDE の `scriptDir("C:\\x.rhai")` が `"C:"`（ドライブ相対）を返し、Rust 側の `parent()`（`C:\`）と食い違う（`main.js:318-325`）

## 6. 決めてもらうこと

1. 案 A で行くか（`save()` / `import` / CLI 診断の挙動変更を受け入れるか）
2. CLI の失敗診断の置き場所を `<base>/.mekiki/artifacts` にするか
   （代案: MCP/IDE と違う temp、または現状の CWD 維持）
3. `save()` の書き込み先を MCP で `--base` 配下に制限するか。
   現状は画像の読み・`save` ともに無制限で、`save_script` だけが base 内に限定されている。
   スクリプトは人間が別環境で再実行する成果物という AGENTS.md §8 の考えからは無制限を維持でよいが、
   「スクリプトは信頼できる」とは明文化されていない（初版の「ユーザーが書くもの」は推論だった）。
   推奨: 今回は制限しない。制限するなら MCP のセキュリティ方針として別途議論
4. §5 の別件のうち、どれを別タスクとして起票するか（1 は小さく、セキュリティなので優先度高めを推奨）
