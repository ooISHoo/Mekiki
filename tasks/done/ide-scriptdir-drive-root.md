# IDE の `scriptDir()` がドライブ直下や区切りなしのパスで誤った base を返す

- 起票: 2026-12-21（`done/save-path-redesign.md` の調査で発見）
- 最終照合: 2026-12-21
- **ステータス: 完了（2026-12-21）** — 種別: バグ / 優先度: 低

## 結果

JS の最小修正を選び、Rust `Path::parent()` と同じ結果を返す小さな純粋関数にした。
あわせて Rust 側で起動引数の相対パスを絶対パスにした。

- `scriptDir` を `ide/src/script-dir.js` に切り出し、`main.js` から import。ルートは区切りごと残す:
  `C:\x.rhai` → `C:\`、`C:/x.rhai` → `C:/`（入力の区切りを保つ）、`\\server\share\x.rhai` → `\\server\share\`、
  `/x.rhai` → `/`。区切りなし（`x.rhai`）は `.`
- テスト: `ide/tests/script-dir.test.js`（上記と `C:\a\x.rhai`、`sub/x.rhai`、UNC 配下）
- `startup_script`（`ide/src-tauri/src/lib.rs`）は `script_location()` 経由で `std::path::absolute`
  を通してから `parent()` を取る（`\\?\` は付かない）。返す `path` も絶対パスなので、
  `rememberScriptPath(startup.path)` が記憶するのも絶対パスになり、再起動後の復元が起動時の CWD に依存しない
- Rust テスト: `relative_script_path_gets_an_absolute_base`、`script_at_a_drive_root_keeps_the_root`

見送り: base の計算を Rust の 1 コマンドに寄せる案は採らなかった（ダイアログ経由のパスは
すでに絶対パスで、JS 側の規則をテストで固定すれば足りるため）。IDE を実際に起動しての確認はしていない。

以下は起票時の内容。

---

## 現状

`ide/src/main.js:324-326`:

```js
function scriptDir(path) {
  return path.replace(/[\\/][^\\/]*$/, "") || ".";
}
```

- `C:\x.rhai` → `"C:"`。これはドライブ相対パス（C: ドライブのカレント）で、`C:\` ではない。
  Rust 側でスクリプトの親を取る `startup_script`（`ide/src-tauri/src/lib.rs:349-369`）は
  `Path::parent()` で `C:\` を返すので、**起動引数で開いたときとダイアログで開いたときで base が変わる**
- 区切りの無いパス（`x.rhai`）は正規表現にマッチせず、**パスそのもの**（`x.rhai`）が base になる。
  コマンドライン引数の相対パスは相対のまま記憶される（`main.js:1421` `rememberScriptPath`）ので、
  再起動後の復元で起こりうるか要確認

`save-path-redesign` の案 A で `save()` と `import` も base 基準になったので、base の誤りは
画像だけでなく書き出し先にも効くようになった。

## 案

- base の計算を Rust 側の 1 コマンド（`Path::parent()` + `std::path::absolute`）に寄せ、
  フロントエンドの正規表現をやめる。CLI と同じ規則を同じコードで保証できる
- 最小修正なら JS 側で `C:` を `C:\` に、区切りなしを `"."` にする

## touchpoints

- `ide/src/main.js` `scriptDir` と呼び出し元（`followScriptDir`, `:1432` 付近）
- `ide/src-tauri/src/lib.rs` にコマンド追加（Rust 側に寄せる場合）
- `ide/tests/` にケース追加（`C:\x.rhai`, `x.rhai`, `\\server\share\x.rhai`）

## 決めてもらうこと

- Rust 側に寄せるか、JS の最小修正にするか
