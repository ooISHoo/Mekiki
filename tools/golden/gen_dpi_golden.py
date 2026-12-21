#!/usr/bin/env python3
"""実機層: Windows が描いた UI を倍率ごとに照合するゴールデン。

合成層（`gen_scale_golden.py`）は OpenCV のプリミティブを描き直す。ここでは
`crates/capture/examples/dpi_fixture.rs` が **GDI で** 描いたウィンドウを使う。
フォントはその DPI 向けのピクセルサイズでヒンティングと ClearType がかかり、
アイコンはシェルが解像度別ビットマップから選ぶ。幾何学的な拡縮では
再現できない二つの描画方式を、表示倍率を切り替えずに手に入れる。

入力は `testdata/golden-dpi/captures/<percent>.png` と同名の `.json`
（要素名・種別・矩形）。要素の矩形がそのまま正解で、本物の DPI 切替で撮った
画像を同じ形式で置けば、そのままこの層のケースになる。

二方向を作る:

- up:   100% で切り出したテンプレートを 125/150/175/200% の画面で探す。
        低 DPI で作ったスクリプトを高 DPI の機械で走らせる状況。
- down: 200% で切り出したテンプレートを 100/125/150/175% で探す。
        候補スケールの集合も方向ごとに Windows の比率に合わせる。

期待値の定義とマニフェストの形は合成層と共有し、Rust 側は同じテストで読む。
フルマップは持たない（極値・サンプル点・ピーク表のみ）。

使い方:
    cargo run -p mekiki-capture --release --example dpi_fixture   # 描画（Windows のみ）
    python tools/golden/gen_dpi_golden.py
    python tools/golden/gen_dpi_golden.py --check
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import cv2

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gen_scale_golden as g  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
OUT_ROOT = REPO_ROOT / "testdata" / "golden-dpi"
CAPTURES = OUT_ROOT / "captures"

# 方向ごとの、テンプレートの出どころ・探す画面・候補スケール。
# 候補は Windows の表示倍率同士の比率。正解が必ず候補に含まれる。
DIRECTIONS = {
    "up": dict(base=100, targets=[125, 150, 175, 200],
               candidates=[1.0, 1.1, 1.25, 1.5, 1.75, 2.0]),
    "down": dict(base=200, targets=[100, 125, 150, 175],
                 candidates=[0.5, 0.625, 0.75, 0.875, 1.0]),
}

# 再レンダリングされた文字列は、ヒンティングで幅が数 px 変わる。
# 植え込み位置からピークを探す半径は合成層より広く取る。
PEAK_PX = 3
# `--check` の許容誤差。合成層（`g.CHECK_ABS` = 1e-5）より緩い。
# ゴールデンは Windows で生成していて、Linux の OpenCV 4.11（CI）で再計算すると、
# 16px アイコンのような分散の小さいテンプレートで極値が最大 2.3e-5 ずれた
# （2026-12-21、Ryzen 9950X3D 上の WSL で再現。合成層は 1.1e-6 以内）。
# float32 の丸めの違いであり、ゴールデンの書き換えを見逃さない程度に抑えて約 4 倍の余裕を取る。
DPI_CHECK_ABS = 1e-4

# ケースが 150 を超えるので、サンプル点は合成層より減らす。
N_SAMPLES = 200

# f32 経路（FFT の CPU と GPU）の許容誤差。合成層の 5e-5 では足りない。
# シェルのフォルダアイコンは輝度幅が 20 階調ほどしかなく、テンプレート側の
# エネルギー tn2 が小さいので、分子の f32 誤差が小さな分母で割られて増幅される
# （2026-11 計測: 125% のフォルダアイコンで 5.3e-5）。低コントラストな本物の
# アイコンを fixture に含める以上、この層だけ許容を広げる。f64 の参照実装は
# 従来どおり `zmd_abs` で照合する。
F32_ABS = 2.0e-4


def load_capture(percent: int) -> tuple:
    png = CAPTURES / f"{percent:03}.png"
    meta = CAPTURES / f"{percent:03}.json"
    if not png.exists() or not meta.exists():
        raise SystemExit(
            f"{png} が無い。先に `cargo run -p mekiki-capture --release --example dpi_fixture` を実行する"
        )
    img = cv2.imread(str(png), cv2.IMREAD_GRAYSCALE)
    info = json.loads(meta.read_text(encoding="utf-8"))
    assert [img.shape[1], img.shape[0]] == info["size"], f"{png}: 画像と JSON の寸法が違う"
    return img, info


def build(fx: g.Fixture) -> dict:
    captures = {p: load_capture(p) for p in sorted({100, *[t for d in DIRECTIONS.values() for t in d["targets"]],
                                                     *[d["base"] for d in DIRECTIONS.values()]})}
    for p, (img, _) in captures.items():
        fx.scene(f"dpi_{p:03}", img)

    templates: dict[str, dict] = {}
    for direction, d in DIRECTIONS.items():
        base_img, base_info = captures[d["base"]]
        for el in base_info["elements"]:
            x, y, w, h = el["rect"]
            tname = f"{el['name']}_b{d['base']}"
            crop = base_img[y:y + h, x:x + w].copy()
            resized = {}
            for c in d["candidates"]:
                sw, sh = g.scaled_size(w, h, c)
                rel = fx.template(f"{tname}_{g.label(c)}", g.resize_to(crop, sw, sh, c))
                resized[g.label(c)] = dict(
                    file=rel, size=[sw, sh], scale=c, interpolation=g.interp_name(c),
                    below_min_size=min(sw, sh) < g.MIN_SCALED_SIDE,
                )
            templates[tname] = dict(
                size=[w, h], base_planted=[x, y], base_file=resized["100"]["file"],
                resized=resized, kind=el["kind"], element=el["name"], base_percent=d["base"],
                direction=direction,
            )

            for target in d["targets"]:
                _, target_info = captures[target]
                target_el = next(e for e in target_info["elements"] if e["name"] == el["name"])
                tx, ty, _, _ = target_el["rect"]
                s = target / d["base"]
                fx.cases.append(dict(
                    name=f"dpi_{target:03}/{tname}", kind="dpi", scene=f"dpi_{target:03}",
                    template=tname, scale=s, planted=[[tx, ty]],
                    candidates=d["candidates"], peak_px=PEAK_PX, n_samples=N_SAMPLES,
                ))
    return templates


def generate() -> dict:
    fx = g.Fixture()
    templates = build(fx)
    scales = sorted({c for d in DIRECTIONS.values() for c in d["candidates"]})
    # 実機の描画に「植え込みが必ず勝つ」ことは要求できない。それ自体が計測なので、
    # 検証は警告に落とし、結果は `found` / `argmax_is_truth` として残る。
    return g.write_fixture(
        OUT_ROOT, fx, templates,
        generator="tools/golden/gen_dpi_golden.py",
        scales=scales, keep_full_map=lambda *_: False, lenient=True,
        header={"source": "crates/capture/examples/dpi_fixture.rs (GDI rendering)",
                "directions": {k: dict(base=v["base"], targets=v["targets"]) for k, v in DIRECTIONS.items()}},
        peak_px=PEAK_PX,
        tolerance_overrides={"zmd_gpu_abs": F32_ABS},
    )


def report(manifest: dict) -> None:
    """種別ごとに「正解スケールで見つかるか」「現行経路はどうか」を集計する。"""
    g.report(manifest, OUT_ROOT)
    print()
    print(f"{'kind':<8} {'dir':<5} {'scale':>6} {'n':>3} {'found':>6} {'argmax ok':>9} "
          f"{'scaled min':>10} {'mismatch max':>12} {'on target':>9} {'>0.7':>5}")
    rows: dict[tuple, list] = {}
    tpl = manifest["templates"]
    for c in manifest["cases"]:
        meta = tpl[c["template"]]
        rows.setdefault((meta["kind"], meta["direction"], c["scale"]), []).append(c)
    for (kind, direction, scale), cases in sorted(rows.items()):
        found = sum(c["scaled"]["found"] for c in cases)
        ok = sum(c["argmax_is_truth"] for c in cases)
        lowest = min(p["score"] for c in cases for p in c["scaled"]["planted_peaks"])
        mism = [c["mismatch"] for c in cases if c["mismatch"]]
        mism_max = max(m["max"] for m in mism) if mism else float("nan")
        on_target = sum(m["peak_on_target"] for m in mism)
        above = sum(m["above_default_threshold"] for m in mism)
        print(f"{kind:<8} {direction:<5} {scale:>6.3f} {len(cases):>3} {found:>6} {ok:>9} "
              f"{lowest:>10.3f} {mism_max:>12.3f} {on_target:>9} {above:>5}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="再生成せず既存ゴールデンを検証する")
    args = parser.parse_args()
    if args.check:
        return g.check(OUT_ROOT, tol=DPI_CHECK_ABS)
    report(generate())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
