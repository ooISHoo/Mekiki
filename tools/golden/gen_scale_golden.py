#!/usr/bin/env python3
"""拡大縮小に対するマッチングのゴールデンフィクスチャを生成する。

`gen_golden.py` が固定するのは「同じ大きさの窓とテンプレートを比べたときの
ZMD スコア」で、そこは触らない。ここで固定するのは **スケールが違うときに
探索が何を返すべきか** という契約で、別ディレクトリ `testdata/golden-scale/` に
出す。既存のゴールデンが一切変わらないことが、現行経路が無変更であることの
証明になる。

## 何を模倣するか

Windows の DPI 設定が変わると、ベクター描画の UI は座標・線幅・フォントを
倍率 `s` で描き直す。ラスタは `s` 倍に補間される。両方を作る:

- `render_<s>`   … 描画命令を同じ乱数列から作り、座標と線幅を `s` 倍して描き直す。
                   DPI 変更の模倣。プリミティブごとの整数丸めが入るので、
                   テンプレートを単純に拡縮したものとは一致しない。
- `resample_<s>` … 1.0 倍シーンを `cv2.resize` しただけ。RDP やズームの模倣で、
                   理想に近い上限を与える。

テンプレートは 1.0 倍シーンから切り出した三種を全スケールで使う:

- `icon16`      … 16x16 の合成アイコン。0.5 倍で 8px になり最小サイズ規則を踏む。
- `patch48`     … 48x48 の模様パッチ。
- `button64x24` … 非正方形。幅と高さの丸めが独立に起きる。

## 取り決め（Rust 側と一致させること）

- 寸法と座標の丸め:   `floor(v * s + 0.5)`。Python の `round` は偶数丸めなので使わない。
- 補間:               縮小は `INTER_AREA`、拡大は `INTER_LINEAR`。
- 縮小側で見つけた座標の戻し: `x_full = x_shrunk * s`（丸めは同上）。
- 縮小後の短辺が `MIN_SCALED_SIDE` 未満のテンプレートは探索から除外する。

## 各ケースが持つ期待値

- `scaled`   … テンプレートを `s` 倍に補間してシーンに当てた ZMD マップ。
               マッチャ本体は無変更なので、既存ゴールデンと同じ厳密さで照合できる。
- `shrunk`   … `s > 1` のとき、シーンを `1/s` に縮めて 1.0 倍テンプレートで当てたマップ。
               「拡大側ではなく縮小側に合わせる」戦略の期待値。
- `mismatch` … 1.0 倍テンプレートをそのまま当てたときの最大値。現行経路が
               どれだけ外すかの記録で、閾値を下げるだけの「修正」を弾く根拠。
- `table`    … 候補スケール全部で当てたときのピーク値と位置。多スケール探索が
               選ぶべき argmax と、隣接スケールとの差 (`margin`) を固定する。
- `hits`     … 正解スケールで NMS が返すべき位置の集合と、その下限 (`hit_floor`)。

`gen_dpi_golden.py`（実機層）は、ケースの組み立てだけを差し替えてここの
`compute_case` / `write_fixture` / `check` をそのまま使う。期待値の定義が
一箇所にあることで、二つの層のマニフェストは同じ形になり、Rust 側は同じ
テストで両方を読む。

使い方:
    python tools/golden/gen_scale_golden.py
    python tools/golden/gen_scale_golden.py --check   # 再生成せず既存ゴールデンを検証
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

import cv2
import numpy as np

# 既存の生成スクリプトから、スコアの定義と共通ユーティリティを借りる。
# 定義を二重に持つと、ZMD の式が片方だけ変わったときに気づけない。
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_golden import (  # noqa: E402
    MAX_FULL_MAP_ELEMS,
    FixtureError,
    _rng,
    hash_seed,
    make_icon,
    write_f32,
    zmd_expected,
)

REPO_ROOT = Path(__file__).resolve().parents[2]
OUT_ROOT = REPO_ROOT / "testdata" / "golden-scale"

BASE_W, BASE_H = 320, 240

# Windows の DPI 比率（100/125/150/175/200% の相互比）と、ズーム代表の 0.9 / 1.1。
SCALES = [0.5, 2.0 / 3.0, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0]

# フルマップを保存するスケールとテンプレート。全部保存すると 20MB を超える。
# マッチャ本体の精度は既存ゴールデンが押さえているので、ここでは縮小・拡大の
# 代表 1 つずつを 1 テンプレートで持てば足りる。残りは極値とサンプル点。
FULL_MAP_SCALES = {"067", "150"}
FULL_MAP_TEMPLATE = "patch48"

# これ未満の短辺になったテンプレートは探索から外す（下限は画素数）。
# ピラミッドの `min_level_size` と同じ 12。8px のアイコンは模様がほぼ消える。
MIN_SCALED_SIDE = 12

# ピーク位置の許容（px）。再レンダリングの整数丸めで ±1 ずれる。
PEAK_TOLERANCE_PX = 1

# 現行の既定閾値。`mismatch` の記録と比べるためにマニフェストに書き出す。
DEFAULT_THRESHOLD = 0.7

# 「離れたスケールでは 1.0 倍テンプレートが外れる」ことは **要求しない**。
# 2026-11 の計測で、64x24 のボタンは 2.0 倍シーンでも 1.0 倍テンプレートで 0.91、
# 48px のパッチは 0.73 を出した。低周波な内容（塗りと直線）は拡縮しても
# 「大きな矩形は矩形」なので ZMD が落ちきらない。外れ方は内容次第であり、
# `mismatch` に計測値として記録し、Rust 側はその再現を確かめる。

# サンプル点の数。gen_golden.py は 2000 だが、ケースが 56 あるので同じ数だと
# マニフェストが 8MB になる。マッチャ本体の精度は既存ゴールデンが押さえており、
# ここでの役目は「リサイズ済み入力でも同じ値が出る」ことの確認なので 400 で足りる。
NUM_SAMPLES = 400

# NMS の期待値。植え込み位置の最小スコアと、それ以外の最大スコアの間に
# この幅が無ければ「分離不能」として記録し、Rust 側は NMS の照合を行わない。
MIN_HIT_GAP = 0.03


def r(v: float) -> int:
    """`floor(v + 0.5)`。Rust 側の `(v + 0.5).floor()` と同じ。"""
    return int(math.floor(v + 0.5))


def label(s: float) -> str:
    return f"{r(s * 100):03d}"


def interp_for(s: float) -> int:
    return cv2.INTER_AREA if s < 1.0 else cv2.INTER_LINEAR


def interp_name(s: float) -> str:
    return "INTER_AREA" if s < 1.0 else "INTER_LINEAR"


def resize_to(img: np.ndarray, w: int, h: int, s: float) -> np.ndarray:
    if (w, h) == (img.shape[1], img.shape[0]):
        return img.copy()
    return cv2.resize(img, (w, h), interpolation=interp_for(s))


def scaled_size(w: int, h: int, s: float) -> tuple[int, int]:
    return r(w * s), r(h * s)


# --------------------------------------------------------------------------
# シーン生成
# --------------------------------------------------------------------------

def draw_list(seed: int, width: int = BASE_W, height: int = BASE_H) -> list[tuple]:
    """`gen_golden.make_ui_scene` と同じ乱数の引き順で描画命令を作る。

    描画は `render` に任せる。命令を先に決めておけば、同じ乱数列から
    任意の倍率のシーンを描き直せる。
    """
    rng = _rng(seed)
    ops: list[tuple] = []
    for _ in range(14):
        x = int(rng.integers(0, max(1, width - 40)))
        y = int(rng.integers(0, max(1, height - 30)))
        w = int(rng.integers(20, 70))
        h = int(rng.integers(12, 40))
        shade = int(rng.integers(60, 210))
        ops.append(("rect", x, y, w, h, shade))
    for _ in range(10):
        p1 = (int(rng.integers(0, width)), int(rng.integers(0, height)))
        p2 = (int(rng.integers(0, width)), int(rng.integers(0, height)))
        ops.append(("line", p1, p2, int(rng.integers(0, 120))))
    for _ in range(12):
        org = (int(rng.integers(0, max(1, width - 60))), int(rng.integers(12, height)))
        text = "".join(chr(int(c)) for c in rng.integers(65, 91, size=int(rng.integers(2, 6))))
        ops.append(("text", org, text, int(rng.integers(0, 90))))
    return ops


def render(ops: list[tuple], s: float, width: int = BASE_W, height: int = BASE_H) -> np.ndarray:
    """描画命令を倍率 `s` で描く。`s = 1.0` なら `make_ui_scene` と同じ絵になる。

    線幅は `max(1, r(s))`、フォント倍率は `0.4 * s`。DPI が変わったときの
    GDI / DirectWrite の振る舞いの近似で、プリミティブごとに整数へ丸めるので
    ラスタを補間したものとは一致しない。それが `render_*` の存在理由。
    """
    w, h = scaled_size(width, height, s)
    img = np.full((h, w), 235, dtype=np.uint8)
    gx = np.linspace(-8, 8, w, dtype=np.float32)
    gy = np.linspace(-8, 8, h, dtype=np.float32)
    img = np.clip(img.astype(np.float32) + gy[:, None] + gx[None, :], 0, 255).astype(np.uint8)

    thick = max(1, r(s))
    for op in ops:
        if op[0] == "rect":
            _, x, y, rw, rh, shade = op
            p1 = (r(x * s), r(y * s))
            p2 = (r((x + rw) * s), r((y + rh) * s))
            cv2.rectangle(img, p1, p2, shade, -1)
            cv2.rectangle(img, p1, p2, max(0, shade - 50), thick)
        elif op[0] == "line":
            _, p1, p2, shade = op
            cv2.line(img, (r(p1[0] * s), r(p1[1] * s)), (r(p2[0] * s), r(p2[1] * s)), shade, thick)
        else:
            _, org, text, shade = op
            cv2.putText(
                img, text, (r(org[0] * s), r(org[1] * s)), cv2.FONT_HERSHEY_SIMPLEX,
                0.4 * s, shade, thick, cv2.LINE_AA,
            )
    return img


def make_icon_at(base_size: int, s: float, seed: int) -> np.ndarray:
    """`gen_golden.make_icon` を倍率 `s` で描き直したもの。

    元の `make_icon` は線幅 2 を固定しており、サイズを変えると図形の比率が
    変わる。それは「解像度別に別のビットマップを持つアイコン」の模倣としては
    正しいが、ここで模倣したいのは DPI でベクター描画が描き直される状況なので、
    線幅も半径も文字も `s` 倍する。`s = 1.0` なら `make_icon(base_size)` と
    同じ絵（ノイズも同じ）になる。
    """
    rng = _rng(seed)
    size = r(base_size * s)
    img = np.full((size, size), 245, dtype=np.uint8)
    thick2 = max(1, r(2 * s))
    cv2.rectangle(img, (r(1 * s), r(1 * s)), (r((base_size - 2) * s), r((base_size - 2) * s)), 25, thick2)
    cv2.circle(img, (r(base_size // 2 * s), r(base_size // 2 * s)), max(2, r(base_size // 4 * s)), 110, -1)
    cv2.line(img, (r(3 * s), r((base_size - 4) * s)), (r((base_size - 4) * s), r(3 * s)), 10, thick2)
    cv2.putText(img, "K", (r(base_size // 5 * s), r((base_size - base_size // 5) * s)),
                cv2.FONT_HERSHEY_SIMPLEX, base_size * s / 44.0, 255, thick2, cv2.LINE_AA)
    noise = rng.integers(-6, 7, img.shape)
    return np.clip(img.astype(np.int32) + noise, 0, 255).astype(np.uint8)


def plant(scene: np.ndarray, patch: np.ndarray, x: int, y: int) -> None:
    ph, pw = patch.shape
    scene[y:y + ph, x:x + pw] = patch


def overlaps(a: tuple[int, int, int, int], b: tuple[int, int, int, int]) -> bool:
    ax, ay, aw, ah = a
    bx, by, bw, bh = b
    return ax < bx + bw and bx < ax + aw and ay < by + bh and by < ay + ah


def pick_textured_patch(
    scene: np.ndarray, w: int, h: int, seed: int, avoid: list[tuple[int, int, int, int]]
) -> tuple[int, int]:
    """分散の大きい位置を、既存の矩形と重ならないように選ぶ。

    2.0 倍で描き直しても画面に収まるよう、縁からは離す。
    """
    rng = _rng(seed)
    height, width = scene.shape
    best = (-1.0, 0, 0)
    for _ in range(3000):
        x = int(rng.integers(4, width - w - 4))
        y = int(rng.integers(4, height - h - 4))
        if any(overlaps((x, y, w, h), o) for o in avoid):
            continue
        std = float(scene[y:y + h, x:x + w].std())
        if std > best[0]:
            best = (std, x, y)
    if best[0] < 0:
        raise FixtureError("テンプレートを置ける場所が無い")
    return best[1], best[2]


# --------------------------------------------------------------------------
# 期待値
# --------------------------------------------------------------------------

def sample_indices(n: int, seed: int, count: int | None = None) -> np.ndarray:
    """マップ全体から決定的に選ぶ。両端は必ず含める。"""
    count = min(count or NUM_SAMPLES, n)
    idx = _rng(seed).choice(n, size=count, replace=False)
    idx = np.unique(np.concatenate([idx, np.array([0, n - 1])]))
    return np.sort(idx)


def expected_map(
    scene: np.ndarray, template: np.ndarray, sample_seed: str, n_samples: int | None = None
) -> tuple[dict, np.ndarray]:
    s = scene.astype(np.float32) / 255.0
    t = template.astype(np.float32) / 255.0
    full = zmd_expected(s, t)
    flat = full.reshape(-1)
    min_v, max_v, min_loc, max_loc = cv2.minMaxLoc(full)
    idx = sample_indices(flat.size, seed=hash_seed(sample_seed), count=n_samples)
    exp = {
        "result_size": [int(full.shape[1]), int(full.shape[0])],
        "min": float(min_v),
        "max": float(max_v),
        "min_loc": [int(min_loc[0]), int(min_loc[1])],
        "max_loc": [int(max_loc[0]), int(max_loc[1])],
        "samples": {
            "indices": [int(i) for i in idx],
            "values": [float(flat[i]) for i in idx],
        },
    }
    return exp, full


def peak_near(full: np.ndarray, x: int, y: int, tol: int = PEAK_TOLERANCE_PX) -> tuple[float, int, int]:
    """`(x, y)` の ±tol 内で最大のスコアと、その位置。"""
    h, w = full.shape
    x0, x1 = max(0, x - tol), min(w, x + tol + 1)
    y0, y1 = max(0, y - tol), min(h, y + tol + 1)
    win = full[y0:y1, x0:x1]
    j, i = np.unravel_index(int(win.argmax()), win.shape)
    return float(win[j, i]), x0 + int(i), y0 + int(j)


def greedy_nms(full: np.ndarray, floor: float, tw: int, th: int) -> list[tuple[int, int, float]]:
    """Rust の `find_matches` と同じ貪欲法: スコア順に見て、既に採った矩形と
    1px でも重なれば捨てる（`max_overlap = 0`）。期待値を「NMS が実際に返す
    位置」で持つためのもので、植え込み位置そのものではない。再レンダリングで
    文字幅が変わると、最良の位置は植え込みから数 px ずれる。"""
    ys, xs = np.nonzero(full >= floor)
    order = np.argsort(-full[ys, xs], kind="stable")
    kept: list[tuple[int, int, float]] = []
    for i in order:
        x, y = int(xs[i]), int(ys[i])
        if any(abs(x - kx) < tw and abs(y - ky) < th for kx, ky, _ in kept):
            continue
        kept.append((x, y, float(full[y, x])))
    return kept


def outside_max(full: np.ndarray, planted: list[tuple[int, int]], tw: int, th: int) -> float:
    """植え込み矩形と重なる位置を除いた最大スコア。

    Rust の NMS は 1px でも重なれば捨てるので、「重ならない位置」の最大が
    NMS の 2 件目以降の候補になる。
    """
    masked = full.copy()
    h, w = full.shape
    for x, y in planted:
        x0, x1 = max(0, x - tw + 1), min(w, x + tw)
        y0, y1 = max(0, y - th + 1), min(h, y + th)
        masked[y0:y1, x0:x1] = -2.0
    return float(masked.max())


# --------------------------------------------------------------------------
# フィクスチャ定義
# --------------------------------------------------------------------------

class Fixture:
    def __init__(self) -> None:
        self.scenes: dict[str, np.ndarray] = {}
        self.templates: dict[str, np.ndarray] = {}
        self.cases: list[dict] = []

    def scene(self, name: str, img: np.ndarray) -> str:
        self.scenes[name] = img
        return f"scenes/{name}.png"

    def template(self, name: str, img: np.ndarray) -> str:
        self.templates[name] = img
        return f"templates/{name}.png"


def build(fx: Fixture) -> dict:
    """フィクスチャを組み立て、マニフェストの `templates` と `cases` を返す。"""

    # ---- 1.0 倍のベースシーンと三つのテンプレート ----
    ops = draw_list(seed=31)
    base = render(ops, 1.0)
    icon_at = (200, 70)
    plant(base, make_icon(16, seed=131), *icon_at)

    avoid = [(icon_at[0], icon_at[1], 16, 16)]
    px, py = pick_textured_patch(base, 48, 48, seed=132, avoid=avoid)
    avoid.append((px, py, 48, 48))
    bx, by = pick_textured_patch(base, 64, 24, seed=133, avoid=avoid)

    templates = {
        "icon16": dict(size=(16, 16), at=icon_at, kind="icon", seed=131),
        "patch48": dict(size=(48, 48), at=(px, py), kind="crop"),
        "button64x24": dict(size=(64, 24), at=(bx, by), kind="crop"),
    }
    base_tpl: dict[str, np.ndarray] = {}
    for name, t in templates.items():
        w, h = t["size"]
        x, y = t["at"]
        base_tpl[name] = base[y:y + h, x:x + w].copy()

    # テンプレートを各スケールに補間したもの。全ケースで共有する。
    resized: dict[str, dict[str, dict]] = {}
    for name, t in templates.items():
        w, h = t["size"]
        resized[name] = {}
        for s in SCALES:
            sw, sh = scaled_size(w, h, s)
            img = resize_to(base_tpl[name], sw, sh, s)
            rel = fx.template(f"{name}_{label(s)}", img)
            resized[name][label(s)] = dict(
                file=rel, size=[sw, sh], scale=s, interpolation=interp_name(s),
                below_min_size=min(sw, sh) < MIN_SCALED_SIDE,
            )

    manifest_templates = {
        name: dict(
            size=list(t["size"]), base_planted=list(t["at"]),
            base_file=resized[name]["100"]["file"], resized=resized[name],
        )
        for name, t in templates.items()
    }

    # ---- 各スケールのシーン ----
    for s in SCALES:
        if s == 1.0:
            continue
        lab = label(s)

        # 再レンダリング。アイコンもそのサイズで描き直す。
        rendered = render(ops, s)
        icon_s = make_icon_at(16, s, seed=131)
        plant(rendered, icon_s, r(icon_at[0] * s), r(icon_at[1] * s))

        # 単純な補間。
        resampled = resize_to(base, *scaled_size(BASE_W, BASE_H, s), s)

        for kind, img in (("render", rendered), ("resample", resampled)):
            scene_name = f"{kind}_{lab}"
            fx.scene(scene_name, img)
            for name, t in templates.items():
                x, y = t["at"]
                fx.cases.append(dict(
                    name=f"{scene_name}/{name}",
                    kind=kind,
                    scene=scene_name,
                    template=name,
                    scale=s,
                    planted=[[r(x * s), r(y * s)]],
                ))

    # ---- repeated: 5 箇所のアイコンを 1.5 倍で描き直す ----
    s = 1.5
    rep_ops = draw_list(seed=34)
    positions = [(20, 20), (140, 30), (250, 90), (60, 160), (200, 180)]
    rep_scene = render(rep_ops, s)
    for x, y in positions:
        plant(rep_scene, make_icon_at(32, s, seed=134), r(x * s), r(y * s))
    fx.scene("repeated_150", rep_scene)
    icon32 = make_icon(32, seed=134)
    resized["icon32"] = {}
    for c in SCALES:
        sw, sh = scaled_size(32, 32, c)
        rel = fx.template(f"icon32_{label(c)}", resize_to(icon32, sw, sh, c))
        resized["icon32"][label(c)] = dict(
            file=rel, size=[sw, sh], scale=c, interpolation=interp_name(c),
            below_min_size=min(sw, sh) < MIN_SCALED_SIDE,
        )
    manifest_templates["icon32"] = dict(
        size=[32, 32], base_planted=None, base_file=resized["icon32"]["100"]["file"],
        resized=resized["icon32"],
    )
    base_tpl["icon32"] = icon32
    fx.cases.append(dict(
        name="repeated_150/icon32", kind="render", scene="repeated_150", template="icon32",
        scale=s, planted=[[r(x * s), r(y * s)] for x, y in positions],
    ))

    # ---- mixed: 同じアイコンが 1.0 倍と 2.0 倍で同居 ----
    mix_ops = draw_list(seed=37)
    mixed = render(mix_ops, 1.0)
    big_at = (40, 150)
    plant(mixed, make_icon(16, seed=131), *icon_at)
    plant(mixed, make_icon_at(16, 2.0, seed=131), *big_at)
    fx.scene("mixed", mixed)
    fx.cases.append(dict(
        name="mixed/icon16", kind="mixed", scene="mixed", template="icon16",
        scale=1.0, planted=[list(icon_at)],
        extra_hits={"200": [list(big_at)]},
    ))

    return dict(templates=manifest_templates, base_templates=base_tpl)


# --------------------------------------------------------------------------
# 期待値の算出
# --------------------------------------------------------------------------

def compute_case(case: dict, fx: Fixture, base_tpl: dict[str, np.ndarray], tpl_meta: dict) -> dict:
    """1 ケース分の期待値を計算する。フルマップは `_maps` に載せて返し、
    書き出すかどうかは呼び出し側が決める。

    ケース辞書の任意キー:
      candidates … 候補スケールの列（既定 `SCALES`）。実機層は上下で別の集合を使う。
      peak_px    … 植え込み位置からピークを探す半径（既定 `PEAK_TOLERANCE_PX`）。
      n_samples  … サンプル点の数（既定 `NUM_SAMPLES`）。
    """
    s = case["scale"]
    lab = label(s)
    scene = fx.scenes[case["scene"]]
    tname = case["template"]
    base_t = base_tpl[tname]
    planted = [tuple(p) for p in case["planted"]]
    candidates = case.get("candidates", SCALES)
    peak_px = case.get("peak_px", PEAK_TOLERANCE_PX)
    n_samples = case.get("n_samples")
    out: dict = {}
    maps: dict[str, np.ndarray] = {}

    def peaks_block(full: np.ndarray, pts: list[tuple[int, int]], tw: int, th: int) -> dict:
        """植え込み位置ごとのピークと、それ以外の最大。`found` は全植え込みが
        他所に勝っているか。実機層ではこれが「正解スケールなら見つかるか」の記録。"""
        hits = [peak_near(full, x, y, tol=peak_px) for x, y in pts]
        outside = outside_max(full, pts, tw, th)
        return dict(
            planted_peaks=[dict(score=v, at=[x, y]) for v, x, y in hits],
            outside_max=outside,
            found=bool(hits and min(v for v, _, _ in hits) > outside),
        )

    # scaled: s 倍に補間したテンプレートをそのまま当てる。
    meta = tpl_meta[tname]["resized"][lab]
    tpl_s = fx.templates[Path(meta["file"]).stem]
    exp, full = expected_map(scene, tpl_s, f"{case['name']}/scaled", n_samples)
    maps["scaled"] = full
    tw, th = tpl_s.shape[1], tpl_s.shape[0]
    exp.update(
        template_file=meta["file"], template_size=meta["size"],
        below_min_size=meta["below_min_size"],
        **peaks_block(full, planted, tw, th),
    )
    out["scaled"] = exp

    # shrunk: 拡大側ではシーンを 1/s に縮めて 1.0 倍テンプレートで当てる。
    # 純粋な補間シーン（resample）では縮め戻すだけなので省く。
    if s > 1.0 and case["kind"] != "resample":
        sw, sh = r(scene.shape[1] / s), r(scene.shape[0] / s)
        shrunk = cv2.resize(scene, (sw, sh), interpolation=cv2.INTER_AREA)
        exp, full = expected_map(shrunk, base_t, f"{case['name']}/shrunk", n_samples)
        maps["shrunk"] = full
        shrunk_planted = [(r(x / s), r(y / s)) for x, y in planted]
        exp.update(
            scene_file=f"scenes/{case['scene']}_shrunk.png", scene_size=[sw, sh],
            template_file=tpl_meta[tname]["base_file"],
            planted=[list(p) for p in shrunk_planted],
            **peaks_block(full, shrunk_planted, base_t.shape[1], base_t.shape[0]),
        )
        out["shrunk"] = exp
        fx.scenes[f"{case['scene']}_shrunk"] = shrunk
    else:
        out["shrunk"] = None

    # mismatch: 1.0 倍テンプレートをそのまま当てる（現行経路）。
    # 200% で切り出したテンプレートが 100% の画面より大きいこともある。その場合
    # 現行経路は探索すらできない（`result_size` が None）ので、記録も無し。
    if s == 1.0 or base_t.shape[0] > scene.shape[0] or base_t.shape[1] > scene.shape[1]:
        out["mismatch"] = None
    else:
        _, full = expected_map(scene, base_t, f"{case['name']}/mismatch")
        _, max_v, _, max_loc = cv2.minMaxLoc(full)
        # ピークが拡縮後の目標矩形に重なる位置に来たか。重なっていれば現行経路は
        # 「位置は当たるがスコアが落ちる」、外れていれば「別の場所を返す」。
        bw, bh = base_t.shape[1], base_t.shape[0]
        inside = any(
            overlaps((int(max_loc[0]), int(max_loc[1]), bw, bh), (x, y, tw, th))
            for x, y in planted
        )
        out["mismatch"] = dict(
            max=float(max_v), max_loc=[int(max_loc[0]), int(max_loc[1])],
            peak_on_target=bool(inside),
            above_default_threshold=bool(max_v >= DEFAULT_THRESHOLD),
        )

    # table: 候補スケール全部。
    table: dict[str, dict] = {}
    for c in candidates:
        cl = label(c)
        meta_c = tpl_meta[tname]["resized"][cl]
        tpl_c = fx.templates[Path(meta_c["file"]).stem]
        if tpl_c.shape[0] > scene.shape[0] or tpl_c.shape[1] > scene.shape[1]:
            continue
        _, full = expected_map(scene, tpl_c, f"{case['name']}/table/{cl}")
        _, max_v, _, max_loc = cv2.minMaxLoc(full)
        table[cl] = dict(max=float(max_v), max_loc=[int(max_loc[0]), int(max_loc[1])],
                         below_min_size=meta_c["below_min_size"])
    out["table"] = table
    eligible = {k: v for k, v in table.items() if not v["below_min_size"]}
    argmax = max(eligible, key=lambda k: eligible[k]["max"])
    out["argmax"] = argmax
    out["argmax_is_truth"] = bool(argmax == lab)
    others = [v["max"] for k, v in eligible.items() if k != argmax]
    out["margin"] = float(eligible[argmax]["max"] - max(others)) if others else None

    # hits: 正解スケールで NMS が返すべき集合と、その閾値。
    hit_sets: dict[str, dict] = {}
    expected_hits = {lab: planted}
    for extra_lab, pts in case.get("extra_hits", {}).items():
        expected_hits[extra_lab] = [tuple(p) for p in pts]
    for hl, pts in expected_hits.items():
        meta_h = tpl_meta[tname]["resized"][hl]
        tpl_h = fx.templates[Path(meta_h["file"]).stem]
        if hl == lab:
            full = maps["scaled"]
        else:
            _, full = expected_map(scene, tpl_h, f"{case['name']}/hits/{hl}", n_samples)
        tw_h, th_h = tpl_h.shape[1], tpl_h.shape[0]
        peaks = [peak_near(full, x, y, tol=peak_px) for x, y in pts]
        lowest = min(v for v, _, _ in peaks)
        outside = outside_max(full, pts, tw_h, th_h)
        gap = lowest - outside
        separable = bool(gap >= MIN_HIT_GAP)
        floor = float(lowest - gap / 2.0) if separable else None
        positions: list[list[int]] = []
        if separable:
            # 閾値を floor に置いた NMS が、植え込みごとに 1 件ずつ、植え込み矩形と
            # 重なる位置を返すこと。返さなければ分離不能として記録する。
            nms = greedy_nms(full, floor, tw_h, th_h)
            covered = [
                any(abs(x - px) < tw_h and abs(y - py) < th_h for x, y, _ in nms) for px, py in pts
            ]
            if len(nms) == len(pts) and all(covered):
                positions = [[x, y] for x, y, _ in nms]
            else:
                separable, floor = False, None
        hit_sets[hl] = dict(
            template_file=meta_h["file"],
            planted=[[x, y] for x, y in pts],
            positions=positions,
            lowest_score=lowest, outside_max=outside,
            separable=separable, floor=floor,
        )
    out["hits"] = hit_sets

    out["_maps"] = maps
    return out


def validate(case: dict, out: dict) -> None:
    """フィクスチャがテストとして意味を持つかを生成時点で確かめる。"""
    name = case["name"]
    s = case["scale"]
    scaled = out["scaled"]

    if not scaled["below_min_size"]:
        # 正解スケールでは、植え込み位置が ±1px でピークになっていること。
        for p, peak in zip(case["planted"], scaled["planted_peaks"]):
            if peak["score"] < scaled["outside_max"]:
                raise FixtureError(
                    f"{name}: 植え込み {p} のスコア {peak['score']:.3f} が"
                    f" 他所の最大 {scaled['outside_max']:.3f} を下回る"
                )
        # 候補スケールの argmax が正解に来るかは **記録に留める**（`argmax_is_truth`）。
        # 2026-11 の計測で、16px アイコンを 0.8 倍した 13px テンプレートが 1.5 倍
        # シーンの無関係な場所で 0.70 を出し、正解スケールの 0.68 を上回った。
        # 小さいテンプレートほど偶然一致しやすいという偏りの実例で、多スケール
        # 探索が「全スケールの最大値」を素朴に取ってはいけない根拠になる。

    if out["shrunk"] is not None:
        for p, peak in zip(out["shrunk"]["planted"], out["shrunk"]["planted_peaks"]):
            if peak["score"] < out["shrunk"]["outside_max"]:
                raise FixtureError(
                    f"{name}: shrunk の植え込み {p} のスコア {peak['score']:.3f} が"
                    f" 他所の最大 {out['shrunk']['outside_max']:.3f} を下回る"
                )



# --------------------------------------------------------------------------
# 書き出しと検証
# --------------------------------------------------------------------------

def tolerance(peak_px: int = PEAK_TOLERANCE_PX, **overrides: float) -> dict:
    """許容誤差。`overrides` で層ごとに個別の値を上書きできる。"""
    base = {
        "comment": (
            "scaled / shrunk のマップはマッチャ本体の出力なので gen_golden.py と同じ"
            " 絶対誤差で照合する。peak_px は再レンダリングの整数丸めに由来する位置の許容。"
            " resampler は Rust 側の補間が OpenCV と一致しないことを前提にした緩い照合。"
        ),
        "zmd_abs": 5.0e-5,
        "zmd_gpu_abs": 5.0e-5,
        "zmd_gpu_vs_cpu_abs": 2.0e-5,
        "peak_px": peak_px,
        "table_abs": 5.0e-5,
        "resampler": {"mean_abs": 1.0 / 255.0, "zmd_min": 0.995, "peak_score_abs": 0.02},
    }
    base.update(overrides)
    return base


def conventions() -> dict:
    return {
        "round": "floor(v * s + 0.5)",
        "downscale_interpolation": "INTER_AREA",
        "upscale_interpolation": "INTER_LINEAR",
        "map_back": "x_full = floor(x_shrunk * s + 0.5)",
        "min_scaled_side": MIN_SCALED_SIDE,
        "default_threshold": DEFAULT_THRESHOLD,
        "min_hit_gap": MIN_HIT_GAP,
    }


def keep_full_map_synthetic(case: dict, key: str, full: np.ndarray) -> bool:
    return (
        case["template"] == FULL_MAP_TEMPLATE
        and label(case["scale"]) in FULL_MAP_SCALES
        and full.size <= MAX_FULL_MAP_ELEMS * 2
    )


def write_fixture(
    out_root: Path,
    fx: Fixture,
    templates: dict,
    *,
    generator: str,
    scales: list[float],
    keep_full_map,
    lenient: bool = False,
    header: dict | None = None,
    peak_px: int = PEAK_TOLERANCE_PX,
    tolerance_overrides: dict | None = None,
) -> dict:
    """`fx` のシーン・テンプレート・ケースから期待値を計算し、`out_root` に書き出す。

    合成層と実機層で共有する。層ごとに違うのはケースの組み立てだけで、
    期待値の定義とマニフェストの形はここで一つに保つ。
    """
    for sub in ("scenes", "templates", "expected"):
        (out_root / sub).mkdir(parents=True, exist_ok=True)
        for p in (out_root / sub).iterdir():
            p.unlink()

    # PNG に落としてから読み直す。Rust が読むのと同じ画素値で期待値を作るため。
    for name, img in list(fx.templates.items()):
        path = out_root / "templates" / f"{name}.png"
        cv2.imwrite(str(path), img)
        fx.templates[name] = cv2.imread(str(path), cv2.IMREAD_GRAYSCALE)
    for name, img in list(fx.scenes.items()):
        path = out_root / "scenes" / f"{name}.png"
        cv2.imwrite(str(path), img)
        fx.scenes[name] = cv2.imread(str(path), cv2.IMREAD_GRAYSCALE)
    base_tpl = {k: fx.templates[Path(templates[k]["base_file"]).stem] for k in templates}

    manifest = {
        "generator": generator,
        "opencv_version": cv2.__version__,
        "numpy_version": np.__version__,
        "pixel_scale": "uint8 / 255.0 -> f32",
        **(header or {}),
        "conventions": conventions(),
        "scales": scales,
        "tolerance": tolerance(peak_px, **(tolerance_overrides or {})),
        "templates": templates,
        "cases": [],
    }

    for case in fx.cases:
        out = compute_case(case, fx, base_tpl, templates)
        try:
            validate(case, out)
        except FixtureError as e:
            if not lenient:
                raise
            print(f"WARN {e}", file=sys.stderr)
        maps = out.pop("_maps")
        for key, full in maps.items():
            if keep_full_map(case, key, full):
                rel = f"expected/{case['name'].replace('/', '_')}_{key}.f32"
                digest = write_f32(out_root / rel, full.reshape(-1))
                out[key]["full_map"] = rel
                out[key]["full_map_sha256"] = digest
            else:
                out[key]["full_map"] = None
        scene = fx.scenes[case["scene"]]
        entry = dict(
            name=case["name"], kind=case["kind"], scale=case["scale"],
            scene=f"scenes/{case['scene']}.png",
            scene_size=[int(scene.shape[1]), int(scene.shape[0])],
            template=case["template"], planted=case["planted"],
            candidates=list(case.get("candidates", SCALES)),
        )
        entry.update(out)
        manifest["cases"].append(entry)

    # shrunk シーンは compute_case の中で追加される。ここで書き出す。
    for name, img in fx.scenes.items():
        path = out_root / "scenes" / f"{name}.png"
        if not path.exists():
            cv2.imwrite(str(path), img)

    (out_root / "manifest.json").write_text(dump_manifest(manifest), encoding="utf-8")
    return manifest


def generate(lenient: bool = False) -> dict:
    fx = Fixture()
    built = build(fx)
    return write_fixture(
        OUT_ROOT, fx, built["templates"],
        generator="tools/golden/gen_scale_golden.py",
        scales=SCALES, keep_full_map=keep_full_map_synthetic, lenient=lenient,
    )


def dump_manifest(manifest: dict) -> str:
    """数値だけの配列を 1 行に畳んだ JSON。

    `indent=2` のままだと 2000 行を超える配列が要素ごとに改行され、差分も
    ファイルも読めなくなる。構造は残したまま、数値の並びだけ詰める。
    """
    import re

    text = json.dumps(manifest, indent=2, ensure_ascii=False)
    number = r"-?\d+(?:\.\d+)?(?:e[+-]?\d+)?"
    pattern = re.compile(r"\[\s*(" + number + r"(?:,\s*" + number + r")*)\s*\]", re.S)
    text = pattern.sub(lambda m: "[" + re.sub(r"\s+", " ", m.group(1)) + "]", text)
    return text + "\n"


CHECK_ABS = 1e-5


def check(out_root: Path = OUT_ROOT, tol: float = CHECK_ABS) -> int:
    """既存のゴールデンを OpenCV で再計算して照合する（再生成はしない）。

    `tol` は極値・フルマップの絶対誤差の許容。ゴールデンは Windows で生成しており、
    Linux の OpenCV では float32 の丸めがわずかに違う。
    """

    def off(got: float, want: float) -> bool:
        return abs(got - want) > tol

    def detail(got: float, want: float) -> str:
        return f"got={got:.8f} stored={want:.8f} diff={abs(got - want):.2e} tol={tol:.0e}"

    manifest_path = out_root / "manifest.json"
    if not manifest_path.exists():
        print(f"manifest が無い: {manifest_path}", file=sys.stderr)
        return 1
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))

    fx = Fixture()
    for p in (out_root / "scenes").glob("*.png"):
        fx.scenes[p.stem] = cv2.imread(str(p), cv2.IMREAD_GRAYSCALE)
    for p in (out_root / "templates").glob("*.png"):
        fx.templates[p.stem] = cv2.imread(str(p), cv2.IMREAD_GRAYSCALE)
    tpl_meta = manifest["templates"]
    base_tpl = {k: fx.templates[Path(v["base_file"]).stem] for k, v in tpl_meta.items()}

    failures = 0
    for stored in manifest["cases"]:
        case = dict(
            name=stored["name"], kind=stored["kind"], scene=Path(stored["scene"]).stem,
            template=stored["template"], scale=stored["scale"], planted=stored["planted"],
            candidates=stored["candidates"], peak_px=manifest["tolerance"]["peak_px"],
        )
        if "hits" in stored:
            extra = {k: v["positions"] for k, v in stored["hits"].items() if k != label(stored["scale"])}
            if extra:
                case["extra_hits"] = extra
        got = compute_case(case, fx, base_tpl, tpl_meta)
        maps = got.pop("_maps")

        for key in ("scaled", "shrunk"):
            if stored.get(key) is None:
                continue
            if off(got[key]["max"], stored[key]["max"]):
                print(f"NG {stored['name']}/{key}: 極値が不一致 "
                      f"({detail(got[key]['max'], stored[key]['max'])})", file=sys.stderr)
                failures += 1
            if stored[key].get("full_map"):
                disk = np.frombuffer((out_root / stored[key]["full_map"]).read_bytes(), dtype="<f4")
                if not np.allclose(disk, maps[key].reshape(-1), atol=tol, rtol=0.0):
                    print(f"NG {stored['name']}/{key}: フルマップが不一致", file=sys.stderr)
                    failures += 1
        if stored["mismatch"] is not None and off(got["mismatch"]["max"], stored["mismatch"]["max"]):
            print(f"NG {stored['name']}/mismatch: 極値が不一致 "
                  f"({detail(got['mismatch']['max'], stored['mismatch']['max'])})", file=sys.stderr)
            failures += 1
        for cl, row in stored["table"].items():
            if cl not in got["table"]:
                print(f"NG {stored['name']}/table/{cl}: 再計算に無い", file=sys.stderr)
                failures += 1
            elif off(got["table"][cl]["max"], row["max"]):
                print(f"NG {stored['name']}/table/{cl}: 極値が不一致 "
                      f"({detail(got['table'][cl]['max'], row['max'])})", file=sys.stderr)
                failures += 1
        if got["argmax"] != stored["argmax"]:
            print(f"NG {stored['name']}: argmax が不一致", file=sys.stderr)
            failures += 1

    if failures:
        print(f"{failures} 件の不一致", file=sys.stderr)
        return 1
    print(f"{out_root.name}: ゴールデンは OpenCV と一致している")
    return 0


def report(manifest: dict, out_root: Path = OUT_ROOT) -> None:
    total_bytes = sum(p.stat().st_size for p in out_root.rglob("*") if p.is_file())
    print(f"OpenCV {cv2.__version__} / numpy {np.__version__}")
    print(f"{len(manifest['cases'])} ケースを {out_root} に生成 ({total_bytes / 1024:.0f} KiB)")
    print(f"{'case':<26} {'scaled':>7} {'shrunk':>7} {'mismatch':>12} {'argmax':>7} {'margin':>7} hits")
    for c in manifest["cases"]:
        scaled = min(p["score"] for p in c["scaled"]["planted_peaks"])
        shrunk = min(p["score"] for p in c["shrunk"]["planted_peaks"]) if c["shrunk"] else float("nan")
        if c["mismatch"]:
            mism = f"{c['mismatch']['max']:.3f}{'@tgt' if c['mismatch']['peak_on_target'] else '@off'}"
        else:
            mism = "-"
        argmax = c["argmax"] + ("" if c["argmax_is_truth"] else "!")
        margin = c["margin"] if c["margin"] is not None else float("nan")
        hits = " ".join(
            f"{k}:{'ok' if v['separable'] else 'NO'}" for k, v in c["hits"].items()
        )
        flag = " (below min size)" if c["scaled"]["below_min_size"] else ""
        print(
            f"{c['name']:<26} {scaled:>7.3f} {shrunk:>7.3f} {mism:>12} {argmax:>7}"
            f" {margin:>7.3f} {hits}{flag}"
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="再生成せず既存ゴールデンを検証する")
    parser.add_argument("--lenient", action="store_true",
                        help="フィクスチャ検証を警告に落とす（計測値を眺めるため。コミットには使わない）")
    args = parser.parse_args()
    if args.check:
        return check()
    manifest = generate(lenient=args.lenient)
    report(manifest)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
