from __future__ import annotations

import argparse
import csv
import io
import math
import struct
import time
import zipfile
from collections import defaultdict
from pathlib import Path

SHAPE_MODE_RAIL = 0
SHAPE_MODE_SUBWAY = 1
SHAPE_MODE_TRAM = 2
SHAPE_MODE_BUS = 3
SHAPE_MODE_FERRY = 4
SHAPE_MODE_CABLE = 5

MODE_GROUP = {
    "high_speed_rail": SHAPE_MODE_RAIL,
    "intercity_rail": SHAPE_MODE_RAIL,
    "regional_rail": SHAPE_MODE_RAIL,
    "rack_rail": SHAPE_MODE_RAIL,
    "funicular": SHAPE_MODE_RAIL,
    "suburban_rail": SHAPE_MODE_SUBWAY,
    "metro": SHAPE_MODE_SUBWAY,
    "tram": SHAPE_MODE_TRAM,
    "bus": SHAPE_MODE_BUS,
    "coach": SHAPE_MODE_BUS,
    "demand_responsive": SHAPE_MODE_BUS,
    "ferry": SHAPE_MODE_FERRY,
    "cable_car": SHAPE_MODE_CABLE,
}

MAGIC = b"UMSGSHP1"


def pack_hop_key(mode_group: int, a: int, b: int) -> int:
    return ((mode_group & 0xFF) << 56) | ((a & 0x0FFFFFFF) << 28) | (b & 0x0FFFFFFF)


def haversine_m(lat1: float, lon1: float, lat2: float, lon2: float) -> float:
    r = 6371000.0
    p1 = math.radians(lat1)
    p2 = math.radians(lat2)
    dp = p2 - p1
    dl = math.radians(lon2 - lon1)
    a = math.sin(dp * 0.5) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl * 0.5) ** 2
    return 2.0 * r * math.asin(min(1.0, math.sqrt(a)))


def perp_dist_m(
    p: tuple[float, float],
    a: tuple[float, float],
    b: tuple[float, float],
    cos_lat: float,
) -> float:
    ax = a[1] * 111320.0 * cos_lat
    ay = a[0] * 111132.0
    bx = b[1] * 111320.0 * cos_lat
    by = b[0] * 111132.0
    px = p[1] * 111320.0 * cos_lat
    py = p[0] * 111132.0
    dx = bx - ax
    dy = by - ay
    len_sq = dx * dx + dy * dy
    if len_sq < 1e-6:
        return math.hypot(px - ax, py - ay)
    t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / len_sq))
    return math.hypot(px - (ax + t * dx), py - (ay + t * dy))


def simplify_dp(pts: list[tuple[float, float]], tol_m: float) -> list[tuple[float, float]]:
    if len(pts) <= 2:
        return pts
    cos_lat = math.cos(math.radians(pts[0][0]))
    keep = [False] * len(pts)
    keep[0] = True
    keep[-1] = True
    stack = [(0, len(pts) - 1)]
    while stack:
        s, e = stack.pop()
        if e <= s + 1:
            continue
        max_d = 0.0
        max_i = s
        a = pts[s]
        b = pts[e]
        for i in range(s + 1, e):
            d = perp_dist_m(pts[i], a, b, cos_lat)
            if d > max_d:
                max_d = d
                max_i = i
        if max_d > tol_m:
            keep[max_i] = True
            stack.append((s, max_i))
            stack.append((max_i, e))
    return [pts[i] for i, k in enumerate(keep) if k]


def cumulative_dist(pts: list[tuple[float, float]]) -> list[float]:
    cum = [0.0] * len(pts)
    for i in range(1, len(pts)):
        cum[i] = cum[i - 1] + haversine_m(pts[i - 1][0], pts[i - 1][1], pts[i][0], pts[i][1])
    return cum


def nearest_index_in_window(
    pts: list[tuple[float, float]],
    cum: list[float],
    lat: float,
    lon: float,
    start_idx: int,
    max_search_dist: float,
) -> tuple[int, float]:
    n = len(pts)
    cos_lat = math.cos(math.radians(lat))
    best_i = start_idx
    best_d = 1e18
    start_cum = cum[start_idx]
    for i in range(start_idx, n):
        if i > start_idx and (cum[i] - start_cum) > max_search_dist:
            break
        dy = (pts[i][0] - lat) * 111132.0
        dx = (pts[i][1] - lon) * 111320.0 * cos_lat
        d = math.hypot(dx, dy)
        if d < best_d:
            best_d = d
            best_i = i
    return best_i, best_d


def match_pattern_to_shape(
    st_coords: list[tuple[float, float]],
    pts: list[tuple[float, float]],
    cum: list[float],
) -> tuple[list[int], float] | None:
    if len(pts) < 2 or len(st_coords) < 2:
        return None
    total_len = cum[-1]
    if total_len < 10.0:
        return None

    first_lat, first_lon = st_coords[0]
    i0, d0 = nearest_index_in_window(pts, cum, first_lat, first_lon, 0, total_len + 1.0)
    if d0 > 550.0:
        return None

    indices = [i0]
    err_sum = d0
    cur_idx = i0
    for k in range(1, len(st_coords)):
        prev_lat, prev_lon = st_coords[k - 1]
        cur_lat, cur_lon = st_coords[k]
        hop_direct = haversine_m(prev_lat, prev_lon, cur_lat, cur_lon)
        window = max(hop_direct * 3.0, hop_direct + 1500.0, 2000.0)
        idx, dist = nearest_index_in_window(pts, cum, cur_lat, cur_lon, cur_idx, window)
        if dist > 600.0:
            return None
        indices.append(idx)
        err_sum += dist
        cur_idx = idx

    return indices, err_sum / len(st_coords)


def find_zip_member(zf: zipfile.ZipFile, suffix: str) -> str | None:
    for name in zf.namelist():
        if name == suffix or name.endswith("/" + suffix):
            return name
    return None


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--clean-dir", required=True)
    parser.add_argument("--raw-dir", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--max-shapes-mb", type=float, default=500.0)
    args = parser.parse_args()

    t0 = time.time()
    clean_dir = Path(args.clean_dir)
    raw_dir = Path(args.raw_dir)
    out_path = Path(args.output)

    stations: dict[int, tuple[float, float]] = {}
    with (clean_dir / "stations.csv").open("r", encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            stations[int(row["station_id"])] = (float(row["lat"]), float(row["lon"]))

    routes: dict[int, tuple[str, str]] = {}
    with (clean_dir / "routes.csv").open("r", encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            routes[int(row["route_id"])] = (row["feed_id"].strip(), row["raw_route_id"].strip())

    patterns_by_feed: dict[str, list[tuple[str, str, int, list[int]]]] = defaultdict(list)
    total_unique_hops: set[int] = set()
    with (clean_dir / "line_patterns.csv").open("r", encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            mode_g = MODE_GROUP.get(row["mode"].strip())
            if mode_g is None:
                continue
            rid = int(row["route_id"])
            feed_route = routes.get(rid)
            if not feed_route:
                continue
            feed_id, raw_route_id = feed_route
            dir_id = (row.get("direction_id") or "").strip()
            sids = [int(x) for x in row["station_ids"].split(";") if x]
            if len(sids) < 2:
                continue
            patterns_by_feed[feed_id].append((raw_route_id, dir_id, mode_g, sids))
            for i in range(len(sids) - 1):
                if sids[i] != sids[i + 1]:
                    total_unique_hops.add(pack_hop_key(mode_g, sids[i], sids[i + 1]))

    zip_map: dict[str, Path] = {}
    for zp in sorted(raw_dir.rglob("*.zip")):
        if zp.stem not in zip_map or "regions" in zp.parts or "montreal" in zp.parts:
            zip_map[zp.stem] = zp

    hops: dict[int, list[tuple[float, float]]] = {}
    feeds_used = 0

    for feed_id, feed_patterns in sorted(patterns_by_feed.items()):
        zp = zip_map.get(feed_id)
        if not zp:
            continue
        try:
            with zipfile.ZipFile(zp, "r") as zf:
                shapes_member = find_zip_member(zf, "shapes.txt")
                trips_member = find_zip_member(zf, "trips.txt")
                if not shapes_member or not trips_member:
                    continue
                sh_size_mb = zf.getinfo(shapes_member).file_size / (1024.0 * 1024.0)
                if sh_size_mb < 0.0001 or sh_size_mb > args.max_shapes_mb:
                    print(
                        f"[GTFS-Shapes] skip {feed_id} (shapes.txt={sh_size_mb:.1f} MB)",
                        flush=True,
                    )
                    continue

                needed_routes = {p[0] for p in feed_patterns}
                route_dir_shapes: dict[tuple[str, str], dict[str, int]] = defaultdict(
                    lambda: defaultdict(int)
                )
                route_all_shapes: dict[str, dict[str, int]] = defaultdict(
                    lambda: defaultdict(int)
                )
                needed_shape_ids: set[str] = set()

                with zf.open(trips_member, "r") as tf:
                    reader = csv.DictReader(io.TextIOWrapper(tf, encoding="utf-8-sig", errors="replace"))
                    for trow in reader:
                        rr = (trow.get("route_id") or "").strip()
                        if rr not in needed_routes:
                            continue
                        sh_id = (trow.get("shape_id") or "").strip()
                        if not sh_id:
                            continue
                        dd = (trow.get("direction_id") or "").strip()
                        route_dir_shapes[(rr, dd)][sh_id] += 1
                        route_all_shapes[rr][sh_id] += 1
                        needed_shape_ids.add(sh_id)

                if not needed_shape_ids:
                    continue

                raw_shapes: dict[str, list[tuple[int, float, float]]] = defaultdict(list)
                with zf.open(shapes_member, "r") as sf:
                    reader = csv.DictReader(io.TextIOWrapper(sf, encoding="utf-8-sig", errors="replace"))
                    for srow in reader:
                        sh_id = (srow.get("shape_id") or "").strip()
                        if sh_id not in needed_shape_ids:
                            continue
                        try:
                            seq = int(float(srow["shape_pt_sequence"]))
                            lat = float(srow["shape_pt_lat"])
                            lon = float(srow["shape_pt_lon"])
                        except (KeyError, ValueError):
                            continue
                        raw_shapes[sh_id].append((seq, lat, lon))

                shapes_pts: dict[str, tuple[list[tuple[float, float]], list[float]]] = {}
                for sh_id, seq_pts in raw_shapes.items():
                    if len(seq_pts) < 2:
                        continue
                    seq_pts.sort(key=lambda x: x[0])
                    pts = [(p[1], p[2]) for p in seq_pts]
                    shapes_pts[sh_id] = (pts, cumulative_dist(pts))
                raw_shapes.clear()

                matched_in_feed = 0
                for raw_route_id, dir_id, mode_g, sids in feed_patterns:
                    if all(
                        pack_hop_key(mode_g, sids[i], sids[i + 1]) in hops
                        for i in range(len(sids) - 1)
                        if sids[i] != sids[i + 1]
                    ):
                        continue
                    dir_cands = route_dir_shapes.get((raw_route_id, dir_id)) or {}
                    all_cands = route_all_shapes.get(raw_route_id) or {}
                    if not dir_cands and not all_cands:
                        continue

                    st_coords = [stations[s] for s in sids if s in stations]
                    if len(st_coords) != len(sids):
                        continue

                    ordered_cands: list[str] = []
                    seen_cands: set[str] = set()
                    for sh_id, _ in sorted(dir_cands.items(), key=lambda x: -x[1])[:8]:
                        if sh_id not in seen_cands:
                            seen_cands.add(sh_id)
                            ordered_cands.append(sh_id)
                    for sh_id, _ in sorted(all_cands.items(), key=lambda x: -x[1])[:16]:
                        if sh_id not in seen_cands:
                            seen_cands.add(sh_id)
                            ordered_cands.append(sh_id)

                    best_match: tuple[str, list[int], float] | None = None
                    for sh_id in ordered_cands:
                        sp = shapes_pts.get(sh_id)
                        if not sp:
                            continue
                        m = match_pattern_to_shape(st_coords, sp[0], sp[1])
                        if m is not None:
                            if best_match is None or m[1] < best_match[2]:
                                best_match = (sh_id, m[0], m[1])
                                if m[1] < 25.0:
                                    break

                    tol = 12.0 if mode_g in (SHAPE_MODE_RAIL, SHAPE_MODE_FERRY) else 8.0
                    if best_match is not None:
                        sh_id, idxs, _ = best_match
                        pts, cum = shapes_pts[sh_id]
                        for i in range(len(sids) - 1):
                            a, b = sids[i], sids[i + 1]
                            if a == b:
                                continue
                            key = pack_hop_key(mode_g, a, b)
                            if key in hops:
                                continue
                            ia, ib = idxs[i], idxs[i + 1]
                            if ib <= ia:
                                continue
                            hop_direct = haversine_m(
                                st_coords[i][0], st_coords[i][1], st_coords[i + 1][0], st_coords[i + 1][1]
                            )
                            seg_len = cum[ib] - cum[ia]
                            if seg_len > max(hop_direct * 3.0, hop_direct + 2000.0):
                                continue
                            raw_seg = [st_coords[i]] + pts[ia : ib + 1] + [st_coords[i + 1]]
                            simp = simplify_dp(raw_seg, tol)
                            interior = simp[1:-1]
                            if interior:
                                hops[key] = interior
                                matched_in_feed += 1
                    else:
                        for i in range(len(sids) - 1):
                            a, b = sids[i], sids[i + 1]
                            if a == b:
                                continue
                            key = pack_hop_key(mode_g, a, b)
                            if key in hops:
                                continue
                            pair_coords = [st_coords[i], st_coords[i + 1]]
                            best_hop: tuple[str, list[int], float] | None = None
                            for sh_id in ordered_cands:
                                sp = shapes_pts.get(sh_id)
                                if not sp:
                                    continue
                                m = match_pattern_to_shape(pair_coords, sp[0], sp[1])
                                if m is not None and m[0][1] > m[0][0]:
                                    if best_hop is None or m[1] < best_hop[2]:
                                        best_hop = (sh_id, m[0], m[1])
                                        if m[1] < 25.0:
                                            break
                            if best_hop is None:
                                continue
                            sh_id, idxs, _ = best_hop
                            pts, cum = shapes_pts[sh_id]
                            ia, ib = idxs[0], idxs[1]
                            hop_direct = haversine_m(
                                pair_coords[0][0], pair_coords[0][1], pair_coords[1][0], pair_coords[1][1]
                            )
                            seg_len = cum[ib] - cum[ia]
                            if seg_len > max(hop_direct * 3.0, hop_direct + 2000.0):
                                continue
                            raw_seg = [pair_coords[0]] + pts[ia : ib + 1] + [pair_coords[1]]
                            simp = simplify_dp(raw_seg, tol)
                            interior = simp[1:-1]
                            if interior:
                                hops[key] = interior
                                matched_in_feed += 1

                if matched_in_feed > 0:
                    feeds_used += 1
                    print(
                        f"[GTFS-Shapes] {feed_id}: +{matched_in_feed} hops (shapes={sh_size_mb:.1f} MB)",
                        flush=True,
                    )
        except Exception as exc:
            print(f"[GTFS-Shapes] warn {feed_id}: {exc}", flush=True)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("wb") as out:
        out.write(MAGIC)
        out.write(struct.pack("<I", len(hops)))
        for key, pts in hops.items():
            cnt = min(len(pts), 65535)
            out.write(struct.pack("<QH", key, cnt))
            for lat, lon in pts[:cnt]:
                out.write(struct.pack("<ff", lat, lon))

    print(
        f"[GTFS-Shapes] Done in {time.time() - t0:.1f}s: {len(hops)}/{len(total_unique_hops)} hops "
        f"from {feeds_used} feeds -> {out_path}",
        flush=True,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
