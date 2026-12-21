# 領域のキャプチャ同士が一致するかを調べる API が無い

- 起票: 2026-12-21
- 最終照合: 2026-12-21
- **ステータス: 完了（2026-12-21）** — 種別: Rhai API 追加 / 優先度: 中

## 結果

案 A を、「決めてもらうこと」の推奨どおりに実装した（261fd13）。

- 名前は `Region.snapshot()` / `Snapshot.changed()` / `Snapshot.wait_change(ms)` / `Snapshot.region()`。
  `to_string` / `to_debug` も付けた
- `wait_change` は**変わって落ち着いた時点**で返す。落ち着きの判定は `Actionability` の安定判定
  （`stable_frames` 回続けて一致）。時間切れの時点でまだ動いていれば `true`（変わったことは確か）、
  一度も変わらなければ `false`。変化の監視間隔は `wait_scan_interval`。`ms <= 0` は既定の待ち時間。
  停止（Shift+Alt+C、`stop`）で止まり、一時停止中の時間は数えない。`wait_still` は足していない
- 閾値は `ChangeDetection` の既定（0.02 / 0.0005）に固定。スクリプトからは変えられない
- `Snapshot.save(path)` と MCP ツールは足していない
- 実装はコアに置いた: `crates/core/src/snapshot.rs`（`Mekiki::snapshot` / `changed_since` /
  `wait_change`、`Snapshot` は輝度を `Arc<[f32]>` で持つので複製は安い）。`frames_match` は
  `pub(crate)` のまま
- Rhai: `crates/scripting/src/api.rs` の `ScriptSnapshot`、`lib.rs` の `register_snapshot`
- ドキュメント: API 契約（`Snapshot` 型と 6 項目）、`docs/script-guide.ja.md` / `.md` の
  「画面が変わったかを確かめる」、`AGENTS.md` §5 の表、`docs/architecture/rhai-api.md`
- テスト: コア 7 本（変わらない / 少数画素 / 新しいページ / 落ち着くまで待つ / 落ち着かなくても true /
  矩形の外の変化は無視 / 停止）、Rhai 3 本（`changed`、`wait_change` の true/false、
  最後のページで抜けるページ送りループ）。Rhai 側の `FakeCapture` に、テストが積んだ画面を
  順に見せる `Screens` を足した
- 案 C（画像キャッシュが上書きを検知しない）は `image-cache-stale-on-overwrite.md` に切り出した

## 現状

「この領域は、さっきと同じ絵か」を Rhai から問う手段が無い。

- `Region.save(path)` は PNG を書くだけで、比較はしない（`crates/scripting/src/lib.rs` の `"save"` 登録）
- 保存した PNG を `image:` テンプレートとして読み直せば比較の代わりになるが、画像キャッシュが
  **パスをキー**にしていて、同じファイル名で上書きしても古い絵のまま照合する
  （`AssetStore::pattern`、`crates/scripting/src/assets.rs:155-166`）。`clear_cache` は Rhai に出ていない
- ファイル名を毎回変えれば回避できるが、キャッシュは消えないので、反復回数に比例してメモリを使う
  （ウィンドウ全体の BGRA なら 1 枚あたり数 MB）
- 代わりに `read_text()` の結果を文字列で比べる方法はある。ただし OCR はキャプチャより重く、
  文字の無い画面（挿絵、図表）どうしでは区別できない

一方、画素差で「同じ」を判定する仕組みはコアに既にある。

- `frames_match(a, b, tolerance, max_changed_ratio)`（`crates/core/src/act.rs:1266`）:
  閾値を超えて変わった画素の**割合**で判定する。カーソルの点滅のような少数画素の変化を無視できる
- これを使うのは 2 か所: 待機中に探索を省くための変化検出
  `ChangeDetection`（既定: tolerance 0.02、max_changed_ratio 0.0005、`act.rs:85-108`）と、
  アクション前の安定判定 `Actionability`（既定: 0.02 / 0.005、`act.rs:23-52`）
- 輝度化は `Frame::to_luma_f32`（`crates/capture/src/lib.rs:417`）

### 必要になった場面

「ページを送る → 送れていなければ終わり」型のループ。電子書籍ビューアーで、ページごとに
選択・コピー・追記してから ← キーを押し、画面が変わらなくなったら抜ける。
今は OCR の文字列比較で書くしかなく、挿絵ページが続くと早く終わってしまう恐れがある。
スライドショー、ページ送りのあるビューアー、「次へ」が最後に無反応になるウィザードなどでも同じ形になる。

## 案

### A（推奨）: スナップショット型を足し、スナップショット自身が元の領域と比べる

```rhai
let snap = area.snapshot();        // 今の絵をメモリに取る（ファイルは書かない）
win.press("left");
if !snap.wait_change(3000) {       // 変わらないまま時間切れなら false
    break;
}
```

| 追加するもの | 戻り値 | 振る舞い |
|---|---|---|
| `Region.snapshot()` | `Snapshot` | 領域を 1 回キャプチャして、矩形と輝度データを持つ |
| `Snapshot.changed()` | `bool` | 同じ矩形を 1 回キャプチャし、`frames_match` で比べる。待たない |
| `Snapshot.wait_change(ms)` | `bool` | 変わるまで待つ。時間切れは `false`（`wait_vanish` と同じ流儀） |
| `Snapshot.region()` | `Region` | 取った矩形（`Match.region()` と対） |

- 比較対象は**スナップショットを取った矩形そのもの**。2 つの領域を渡す形にしないので、
  大きさの食い違いが起きない。ウィンドウを動かした場合は、元の位置の画面と比べることになる（ドキュメントに書く）
- 判定の閾値は `ChangeDetection` の既定（0.02 / 0.0005）に揃える。「何か変わったか」を見る用途なので、
  安定判定の 0.005 より厳しいほうが合う
- `wait_change` は「変わった」だけで返すか、変わった後に落ち着く（`Actionability` と同じく
  連続フレームが一致する）まで待ってから返すかを決める（下記）。ページめくりのアニメーション中に
  次のスナップショットを取ると、最後のページで 1 回余計に回ってしまうので、落ち着くまで待つほうが使いやすい
- `Snapshot` はファイルを書かず、画像キャッシュにも入らない。変数が捨てられればメモリも返る
- 「問い合わせは bool、`expect` は大きく失敗する」という語彙の分け方（`docs/architecture/rhai-api.md`
  「Queries and assertions are separate vocabularies」）に合わせ、`changed` と `wait_change` は
  問い合わせ側に置く。`expect` 側（変わらなければ診断つきで失敗）は今回は足さない

### B: 指紋（ハッシュ）を文字列で返す

`area.fingerprint() -> string` を足し、スクリプトが文字列で比べる。

- 実装は最小で、値を変数にもファイルにも持ち越せる
- ただし完全一致しか判定できない。キャレットの点滅、時計、アンチエイリアスの揺れで「変わった」になる。
  輝度を量子化して丸める案もあるが、境界をまたぐ 1 画素で結果が変わる問題は残る

### C: 画像キャッシュの問題だけ直す

`image:` の照合時にファイルの更新時刻を見てキャッシュを捨てる。`save` → `target("image:prev.png").similar(0.99).exists()` で比較できるようになる。

- 新しい API が要らない
- ただし毎回 PNG のエンコード・書き込み・読み込みが入り、テンプレート照合（全面の相関計算）は画素差よりずっと重い。
  「一致の度合い」も相関スコアで、`frames_match` の割合とは意味が違う
- キャッシュの扱い自体は、テンプレートを差し替えながら IDE で試す場面でも直したほうがよいので、
  A を採っても別チケットにする価値はある

## touchpoints（案 A）

- `api/rhai-api.toml`: `Snapshot` 型（`[[types]]`）と上の 4 項目。生成物は `cargo run -p mekiki-api-gen` で更新
  （`api/generated/rhai-api.md`、`ide/src/mekiki-api.generated.json`）
- `crates/scripting/src/api.rs`: `ScriptSnapshot`（`rt` 共有、`Region`、輝度 `Vec<f32>`）
- `crates/scripting/src/lib.rs`: `register_type_with_name::<ScriptSnapshot>("Snapshot")` と各関数の登録。
  `wait_change` は `sleep` と同じく割り込み（Shift+Alt+C、`stop`）で止まること
- `crates/core/src/act.rs`: `frames_match` は `pub(crate)`。`Mekiki` に比較用のメソッドを生やすか、公開範囲を広げる
- テスト（`crates/scripting/tests/script.rs`）: 今の `FakeCapture` は毎回同じフレームを返すので、
  呼ぶたびに中身を差し替えられる形にする。「同じ → false」「少数画素だけ違う → false」「大きく違う → true」
  「時間切れ → false」「途中で変わる → true」
- ドキュメント: `docs/script-guide.ja.md`（マスター）と英語版、`docs/architecture/rhai-api.md`、
  `AGENTS.md` §5 の表（「Look without failing」の行の近く）

## 決めてもらうこと

- 案 A / B / C のどれにするか（A を推奨。C のキャッシュ修正は別チケットでも）
- 名前: `snapshot` / `changed` / `wait_change` でよいか（`changed_since(snap)` のように Region 側に持たせる形もある）
- `wait_change` は「変わった時点」で返すか、「変わって落ち着いた時点」で返すか。
  あるいは別に `wait_still(ms)` を足すか
- 閾値をスクリプトから変えられるようにするか（`changed(ratio)` のような引数違いの多重定義は後からでも足せる）
- `Snapshot.save(path)` も足すか（証跡として、比べた絵を残したい場合）
- MCP にツールとして出すか（エージェントの探索中に「押したら変わったか」を問えると便利だが、スクリプト側だけでも足りる）
