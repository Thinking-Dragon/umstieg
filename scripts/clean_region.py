from __future__ import annotations

import argparse
import csv
import datetime as dt
import io
import json
import math
import zipfile
from collections import defaultdict
from pathlib import Path

NUM_DAYS = 384

MODE_BITS = {
    "high_speed_rail": 0,
    "intercity_rail": 1,
    "regional_rail": 2,
    "suburban_rail": 3,
    "rack_rail": 4,
    "metro": 5,
    "tram": 6,
    "bus": 7,
    "coach": 8,
    "demand_responsive": 9,
    "ferry": 10,
    "cable_car": 11,
    "funicular": 12,
    "other": 13,
}


def haversine_m(lat1: float, lon1: float, lat2: float, lon2: float) -> float:
    r = 6371000.0
    p1 = math.radians(lat1)
    p2 = math.radians(lat2)
    dp = math.radians(lat2 - lat1)
    dl = math.radians(lon2 - lon1)
    a = math.sin(dp * 0.5) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl * 0.5) ** 2
    return 2.0 * r * math.asin(min(1.0, math.sqrt(a)))


def bbox_contains(bbox: list[float], lat: float, lon: float) -> bool:
    min_lat, max_lat, min_lon, max_lon = bbox
    if not (min_lat <= lat <= max_lat):
        return False
    if min_lon <= max_lon:
        return min_lon <= lon <= max_lon
    return lon >= min_lon or lon <= max_lon


def parse_gtfs_time(val: str) -> int | None:
    s = (val or "").strip()
    if not s:
        return None
    parts = s.split(":")
    if len(parts) != 3:
        return None
    try:
        return int(parts[0]) * 3600 + int(parts[1]) * 60 + int(parts[2])
    except ValueError:
        return None


def parse_ymd(val: str) -> dt.date | None:
    s = (val or "").strip()
    if len(s) != 8:
        return None
    try:
        return dt.date(int(s[0:4]), int(s[4:6]), int(s[6:8]))
    except ValueError:
        return None


def map_mode(raw_type: str) -> str:
    try:
        rt = int((raw_type or "").strip())
    except ValueError:
        rt = 3
    if rt == 101:
        return "high_speed_rail"
    if rt == 102:
        return "intercity_rail"
    if rt in (103, 106, 107):
        return "regional_rail"
    if rt == 109:
        return "suburban_rail"
    if rt == 116:
        return "rack_rail"
    if rt == 2 or (100 <= rt < 200):
        return "regional_rail"
    if rt == 1 or (400 <= rt < 500):
        return "metro"
    if rt == 0 or (900 <= rt < 1000):
        return "tram"
    if rt == 4 or (1000 <= rt < 1100):
        return "ferry"
    if rt in (5, 6) or (1300 <= rt < 1400):
        return "cable_car"
    if rt == 7 or (1400 <= rt < 1500):
        return "funicular"
    if 200 <= rt < 300:
        return "coach"
    if 1500 <= rt < 1600:
        return "demand_responsive"
    if rt == 3 or (700 <= rt < 800):
        return "bus"
    return "bus"


def normalize_color(raw: str, mode: str) -> str:
    c = (raw or "").strip().lstrip("#").upper()
    if c in ("FFD900", "FFD100"):
        return "C99700"
    if len(c) == 6 and all(ch in "0123456789ABCDEF" for ch in c):
        return c
    defaults = {
        "high_speed_rail": "B91C1C",
        "intercity_rail": "DC0018",
        "regional_rail": "1D4ED8",
        "suburban_rail": "1E3A8A",
        "rack_rail": "1D4ED8",
        "metro": "0095E6",
        "tram": "0284C7",
        "bus": "D97706",
        "coach": "B45309",
        "demand_responsive": "7C3AED",
        "ferry": "0E7490",
        "cable_car": "15803D",
        "funicular": "166534",
    }
    return defaults.get(mode, "475569")


def build_service_bitset(
    cal_rows: dict[str, tuple[list[int], dt.date, dt.date]],
    cal_dates: dict[str, list[tuple[dt.date, int]]],
    epoch_start: dt.date,
) -> dict[str, int]:
    all_sids = set(cal_rows.keys()) | set(cal_dates.keys())
    feed_min_start = min((s for _, s, _ in cal_rows.values()), default=epoch_start)
    out: dict[str, int] = {}
    for sid in all_sids:
        bits = 0
        if sid in cal_rows:
            weekdays, sdate, edate = cal_rows[sid]
            for d_idx in range(NUM_DAYS):
                d = epoch_start + dt.timedelta(days=d_idx)
                if (sdate <= d <= edate or (feed_min_start > epoch_start and d < feed_min_start)) and weekdays[d.weekday()] == 1:
                    bits |= 1 << d_idx
        for d, exc in cal_dates.get(sid, []):
            d_idx = (d - epoch_start).days
            if 0 <= d_idx < NUM_DAYS:
                if exc == 1:
                    bits |= 1 << d_idx
                elif exc == 2:
                    bits &= ~(1 << d_idx)
        if bits == 0:
            if sid in cal_rows:
                weekdays, _, _ = cal_rows[sid]
                for d_idx in range(NUM_DAYS):
                    d = epoch_start + dt.timedelta(days=d_idx)
                    if weekdays[d.weekday()] == 1:
                        bits |= 1 << d_idx
            else:
                bits = (1 << NUM_DAYS) - 1
        out[sid] = bits
    return out


def open_csv_in_zip(zf: zipfile.ZipFile, filename: str):
    names = {n.lower(): n for n in zf.namelist()}
    target = names.get(filename.lower())
    if target is None:
        return None
    raw = zf.open(target, "r")
    return csv.DictReader(io.TextIOWrapper(raw, encoding="utf-8-sig", newline=""))


def clean_region(region: dict, raw_region_dir: Path, out_dir: Path, epoch_start: dt.date) -> dict:
    region_id: str = region["id"]
    default_tz: str = region.get("timezone", "UTC")
    bbox: list[float] = region["bbox"]
    out_dir.mkdir(parents=True, exist_ok=True)
    gtfs_dir = raw_region_dir / "gtfs"

    stations: list[dict] = []
    station_grid: dict[tuple[int, int], list[int]] = defaultdict(list)
    stops: list[dict] = []
    agencies: list[tuple[int, str, str, str, str]] = []
    routes: list[tuple[int, int, str, str, str, str, str, str, str]] = []
    services: list[tuple[int, str, str, str]] = []
    pattern_map: dict[tuple[int, str, str, tuple[int, ...]], int] = {}
    patterns: list[tuple[int, int, str, int, str, str]] = []
    trips_out: list[tuple[int, int, int, int, str, str, int, str]] = []
    stop_times_path = out_dir / "stop_times.csv"
    explicit_transfers: dict[tuple[int, int], int] = {}

    def add_station(name: str, lat: float, lon: float, ext_code: str, tz: str) -> int:
        gx = int(lat * 1000)
        gy = int(lon * 1000)
        name_l = name.strip().lower()
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                for sid in station_grid.get((gx + dx, gy + dy), ()):
                    st = stations[sid]
                    dist = haversine_m(lat, lon, st["lat"], st["lon"])
                    if dist <= 18.0:
                        return sid
                    if dist <= 90.0 and st["name"].strip().lower() == name_l:
                        return sid
        sid = len(stations)
        stations.append({
            "station_id": sid,
            "name": name.strip() or f"Stop {sid}",
            "lat": lat,
            "lon": lon,
            "external_code": ext_code,
            "region_id": region_id,
            "timezone": tz or default_tz,
            "default_min_transfer_s": 180,
            "modes_mask": 0,
        })
        station_grid[(gx, gy)].append(sid)
        return sid

    feed_ids = [f["id"] for f in region.get("gtfsFeeds", [])]
    if not feed_ids and gtfs_dir.exists():
        feed_ids = sorted(p.stem for p in gtfs_dir.glob("*.zip"))

    with open(stop_times_path, "w", encoding="utf-8", newline="") as st_f:
        st_writer = csv.writer(st_f)
        st_writer.writerow(["trip_id", "stop_seq", "station_id", "stop_id", "arr_s", "dep_s", "pickup_type", "drop_off_type"])

        for fid in feed_ids:
            zpath = gtfs_dir / f"{fid}.zip"
            if not zpath.exists():
                continue
            with zipfile.ZipFile(zpath, "r") as zf:
                agency_id_map: dict[str, int] = {}
                agency_tz_map: dict[int, str] = {}
                default_agency_id = len(agencies)
                ar = open_csv_in_zip(zf, "agency.txt")
                if ar is not None:
                    for r in ar:
                        raw_aid = (r.get("agency_id") or fid).strip()
                        aid = len(agencies)
                        agency_id_map[raw_aid] = aid
                        if len(agency_id_map) == 1:
                            default_agency_id = aid
                        tz = (r.get("agency_timezone") or default_tz).strip() or default_tz
                        agency_tz_map[aid] = tz
                        agencies.append((aid, fid, raw_aid, (r.get("agency_name") or fid).strip(), tz))
                if not agency_id_map:
                    agency_id_map[fid] = default_agency_id
                    agency_tz_map[default_agency_id] = default_tz
                    agencies.append((default_agency_id, fid, fid, fid, default_tz))
                feed_tz = agency_tz_map.get(default_agency_id, default_tz)

                raw_stops: dict[str, dict] = {}
                sr = open_csv_in_zip(zf, "stops.txt")
                if sr is None:
                    continue
                for r in sr:
                    try:
                        lat = float(r.get("stop_lat") or "")
                        lon = float(r.get("stop_lon") or "")
                    except ValueError:
                        continue
                    if not bbox_contains(bbox, lat, lon):
                        continue
                    rsid = (r.get("stop_id") or "").strip()
                    if not rsid:
                        continue
                    raw_stops[rsid] = {
                        "name": (r.get("stop_name") or "").strip(),
                        "lat": lat,
                        "lon": lon,
                        "parent": (r.get("parent_station") or "").strip(),
                        "platform": (r.get("platform_code") or "").strip(),
                        "code": (r.get("stop_code") or "").strip(),
                        "loc_type": (r.get("location_type") or "0").strip(),
                        "tz": (r.get("stop_timezone") or feed_tz).strip() or feed_tz,
                    }

                parent_to_station: dict[str, int] = {}
                for rsid, info in raw_stops.items():
                    if info["loc_type"] == "1":
                        parent_to_station[rsid] = add_station(info["name"], info["lat"], info["lon"], info["code"], info["tz"])

                raw_stop_to_ids: dict[str, tuple[int, int]] = {}
                for rsid, info in raw_stops.items():
                    if info["loc_type"] in ("2", "3", "4"):
                        continue
                    if rsid in parent_to_station:
                        stid = parent_to_station[rsid]
                    elif info["parent"] and info["parent"] in parent_to_station:
                        stid = parent_to_station[info["parent"]]
                    elif info["parent"] and info["parent"] in raw_stops:
                        p = raw_stops[info["parent"]]
                        stid = add_station(p["name"], p["lat"], p["lon"], p["code"], p["tz"])
                        parent_to_station[info["parent"]] = stid
                    else:
                        stid = add_station(info["name"], info["lat"], info["lon"], info["code"], info["tz"])
                    clean_stop_id = len(stops)
                    stops.append({
                        "stop_id": clean_stop_id,
                        "station_id": stid,
                        "name": info["name"] or stations[stid]["name"],
                        "lat": info["lat"],
                        "lon": info["lon"],
                        "platform_code": info["platform"],
                        "wheelchair_boarding": "",
                    })
                    raw_stop_to_ids[rsid] = (stid, clean_stop_id)

                route_map: dict[str, tuple[int, str]] = {}
                rr = open_csv_in_zip(zf, "routes.txt")
                if rr is None:
                    continue
                for r in rr:
                    raw_rid = (r.get("route_id") or "").strip()
                    if not raw_rid:
                        continue
                    aid = agency_id_map.get((r.get("agency_id") or "").strip(), default_agency_id)
                    mode = map_mode(r.get("route_type") or "3")
                    short_name = (r.get("route_short_name") or "").strip()
                    long_name = (r.get("route_long_name") or "").strip()
                    if not short_name:
                        short_name = long_name[:18] or raw_rid[:12]
                    color = normalize_color(r.get("route_color") or "", mode)
                    clean_rid = len(routes)
                    routes.append((clean_rid, aid, fid, raw_rid, short_name, long_name, mode, str(r.get("route_type") or "3"), color))
                    route_map[raw_rid] = (clean_rid, mode)

                cal_rows: dict[str, tuple[list[int], dt.date, dt.date]] = {}
                cr = open_csv_in_zip(zf, "calendar.txt")
                if cr is not None:
                    for r in cr:
                        sid = (r.get("service_id") or "").strip()
                        sdate = parse_ymd(r.get("start_date") or "")
                        edate = parse_ymd(r.get("end_date") or "")
                        if not sid or not sdate or not edate:
                            continue
                        w = [int(r.get(d) or 0) for d in ("monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday")]
                        cal_rows[sid] = (w, sdate, edate)

                cal_dates: dict[str, list[tuple[dt.date, int]]] = defaultdict(list)
                cdr = open_csv_in_zip(zf, "calendar_dates.txt")
                if cdr is not None:
                    for r in cdr:
                        sid = (r.get("service_id") or "").strip()
                        d = parse_ymd(r.get("date") or "")
                        if not sid or not d:
                            continue
                        try:
                            exc = int(r.get("exception_type") or "1")
                        except ValueError:
                            exc = 1
                        cal_dates[sid].append((d, exc))

                horizon_end = (epoch_start + dt.timedelta(days=NUM_DAYS - 1)).isoformat()
                epoch_iso = epoch_start.isoformat()
                svc_bits = build_service_bitset(cal_rows, cal_dates, epoch_start)
                svc_map: dict[str, int] = {}
                for raw_sid, bits in svc_bits.items():
                    clean_sid = len(services)
                    services.append((clean_sid, epoch_iso, horizon_end, bits.bit_count(), f"{bits:096x}"))
                    svc_map[raw_sid] = clean_sid

                trip_meta: dict[str, tuple[int, str, int, str, str]] = {}
                tr = open_csv_in_zip(zf, "trips.txt")
                if tr is None:
                    continue
                for r in tr:
                    raw_tid = (r.get("trip_id") or "").strip()
                    raw_rid = (r.get("route_id") or "").strip()
                    raw_sid = (r.get("service_id") or "").strip()
                    if not raw_tid or raw_rid not in route_map:
                        continue
                    if raw_sid not in svc_map:
                        clean_sid = len(services)
                        all_bits = (1 << NUM_DAYS) - 1
                        services.append((clean_sid, epoch_iso, horizon_end, NUM_DAYS, f"{all_bits:096x}"))
                        svc_map[raw_sid] = clean_sid
                    clean_rid, mode = route_map[raw_rid]
                    trip_meta[raw_tid] = (
                        clean_rid,
                        mode,
                        svc_map[raw_sid],
                        (r.get("direction_id") or "0").strip(),
                        (r.get("trip_headsign") or "").strip(),
                    )

                trip_stops: dict[str, list[tuple[int, int, int, int, int]]] = defaultdict(list)
                str_reader = open_csv_in_zip(zf, "stop_times.txt")
                if str_reader is None:
                    continue
                for r in str_reader:
                    raw_tid = (r.get("trip_id") or "").strip()
                    if raw_tid not in trip_meta:
                        continue
                    rsid = (r.get("stop_id") or "").strip()
                    ids = raw_stop_to_ids.get(rsid)
                    if ids is None:
                        continue
                    arr_s = parse_gtfs_time(r.get("arrival_time") or "")
                    dep_s = parse_gtfs_time(r.get("departure_time") or "")
                    if arr_s is None and dep_s is None:
                        continue
                    if arr_s is None:
                        arr_s = dep_s
                    if dep_s is None:
                        dep_s = arr_s
                    try:
                        seq = int(r.get("stop_sequence") or "0")
                    except ValueError:
                        seq = 0
                    trip_stops[raw_tid].append((seq, ids[0], ids[1], arr_s, dep_s))

                for raw_tid, seq_list in trip_stops.items():
                    if len(seq_list) < 2:
                        continue
                    seq_list.sort(key=lambda x: x[0])
                    deduped = [seq_list[0]]
                    for item in seq_list[1:]:
                        if item[1] != deduped[-1][1]:
                            deduped.append(item)
                    if len(deduped) < 2:
                        continue
                    clean_rid, mode, clean_sid, direction_id, headsign = trip_meta[raw_tid]
                    st_seq = tuple(x[1] for x in deduped)
                    mode_bit = 1 << MODE_BITS.get(mode, 13)
                    for stid in st_seq:
                        stations[stid]["modes_mask"] |= mode_bit
                    pkey = (clean_rid, direction_id, mode, st_seq)
                    pid = pattern_map.get(pkey)
                    if pid is None:
                        pid = len(patterns)
                        pattern_map[pkey] = pid
                        patterns.append((pid, clean_rid, mode, len(st_seq), direction_id, ";".join(str(x) for x in st_seq)))
                    clean_tid = len(trips_out)
                    first_dep = deduped[0][4]
                    trips_out.append((clean_tid, clean_rid, pid, clean_sid, direction_id, headsign, first_dep, fid))
                    for pos, (_, stid, stop_id, arr_s, dep_s) in enumerate(deduped):
                        st_writer.writerow([clean_tid, pos, stid, stop_id, arr_s, dep_s, 0, 0])

                txr = open_csv_in_zip(zf, "transfers.txt")
                if txr is not None:
                    for r in txr:
                        f_ids = raw_stop_to_ids.get((r.get("from_stop_id") or "").strip())
                        t_ids = raw_stop_to_ids.get((r.get("to_stop_id") or "").strip())
                        if not f_ids or not t_ids or f_ids[0] == t_ids[0]:
                            continue
                        try:
                            mt = int(r.get("min_transfer_time") or "180")
                        except ValueError:
                            mt = 180
                        k = (f_ids[0], t_ids[0])
                        if k not in explicit_transfers or mt < explicit_transfers[k]:
                            explicit_transfers[k] = max(60, mt)

    pat_counts = defaultdict(int)
    for t in trips_out:
        pat_counts[t[2]] += 1

    with open(out_dir / "stations.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["station_id", "name", "lat", "lon", "external_code", "region_id", "timezone", "default_min_transfer_s", "modes_mask"])
        for st in stations:
            w.writerow([
                st["station_id"],
                st["name"],
                f"{st['lat']:.7f}",
                f"{st['lon']:.7f}",
                st["external_code"],
                st["region_id"],
                st["timezone"],
                st["default_min_transfer_s"],
                st["modes_mask"],
            ])

    with open(out_dir / "stops.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["stop_id", "station_id", "name", "lat", "lon", "platform_code", "wheelchair_boarding"])
        for sp in stops:
            w.writerow([sp["stop_id"], sp["station_id"], sp["name"], f"{sp['lat']:.7f}", f"{sp['lon']:.7f}", sp["platform_code"], sp["wheelchair_boarding"]])

    with open(out_dir / "agencies.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["agency_id", "feed_id", "raw_agency_id", "name", "timezone"])
        w.writerows(agencies)

    with open(out_dir / "routes.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["route_id", "agency_id", "feed_id", "raw_route_id", "short_name", "long_name", "mode", "raw_route_type", "color"])
        w.writerows(routes)

    with open(out_dir / "services.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["service_id", "start_date", "end_date", "active_day_count", "active_days_hex"])
        w.writerows(services)

    with open(out_dir / "line_patterns.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["line_pattern_id", "route_id", "direction_id", "mode", "stop_count", "station_ids", "pickup_types", "drop_off_types"])
        for pid, rid, mode, nstops, dir_id, seq_str in patterns:
            zeros = ";".join(["0"] * nstops)
            w.writerow([pid, rid, dir_id, mode, nstops, seq_str, zeros, zeros])

    with open(out_dir / "trips.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["trip_id", "route_id", "line_pattern_id", "service_id", "direction_id", "headsign", "first_dep_s", "feed_id"])
        w.writerows(trips_out)

    footpaths: dict[tuple[int, int], tuple[int, int, str]] = {}
    for (u, v), mt in explicit_transfers.items():
        d = int(round(haversine_m(stations[u]["lat"], stations[u]["lon"], stations[v]["lat"], stations[v]["lon"])))
        footpaths[(u, v)] = (max(mt, int(d / 1.25) + 45), d, "explicit")

    fp_grid: dict[tuple[int, int], list[int]] = defaultdict(list)
    for st in stations:
        if st["modes_mask"] == 0:
            continue
        fp_grid[(int(st["lat"] * 250), int(st["lon"] * 250))].append(st["station_id"])

    for st in stations:
        if st["modes_mask"] == 0:
            continue
        u = st["station_id"]
        gx = int(st["lat"] * 250)
        gy = int(st["lon"] * 250)
        neighbors: list[tuple[float, int]] = []
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                for v in fp_grid.get((gx + dx, gy + dy), ()):
                    if v == u:
                        continue
                    d = haversine_m(st["lat"], st["lon"], stations[v]["lat"], stations[v]["lon"])
                    if d <= 420.0:
                        neighbors.append((d, v))
        neighbors.sort()
        for d, v in neighbors[:12]:
            walk_s = max(60, int(round(d / 1.2)) + 45)
            key = (u, v)
            if key not in footpaths or walk_s < footpaths[key][0]:
                footpaths[key] = (walk_s, int(round(d)), "spatial")

    with open(out_dir / "station_footpaths.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["from_station_id", "to_station_id", "min_transfer_s", "distance_m", "source"])
        for (u, v), (ws, dm, src) in sorted(footpaths.items()):
            w.writerow([u, v, ws, dm, src])

    gbfs_rows: list[tuple] = []
    for gbfs in region.get("gbfsFeeds", []):
        gid = gbfs["id"]
        provider_name = gbfs.get("provider", gid)
        gdir = raw_region_dir / "gbfs" / gid
        si_path = gdir / "station_information.json"
        ss_path = gdir / "station_status.json"
        if not si_path.exists():
            continue
        si = json.loads(si_path.read_text(encoding="utf-8"))
        status_map: dict[str, tuple[int, int]] = {}
        if ss_path.exists():
            ss = json.loads(ss_path.read_text(encoding="utf-8"))
            for item in ss.get("data", {}).get("stations", []):
                status_map[str(item.get("station_id", ""))] = (
                    int(item.get("num_bikes_available", 0) or 0),
                    int(item.get("num_docks_available", 0) or 0),
                )
        for item in si.get("data", {}).get("stations", []):
            try:
                lat = float(item["lat"])
                lon = float(item["lon"])
            except (KeyError, ValueError, TypeError):
                continue
            if not bbox_contains(bbox, lat, lon):
                continue
            bsid = str(item.get("station_id", ""))
            bikes, docks = status_map.get(bsid, (5, 5))
            gbfs_rows.append((
                gid,
                provider_name,
                bsid,
                str(item.get("name", "")).strip(),
                f"{lat:.6f}",
                f"{lon:.6f}",
                int(item.get("capacity", 0) or 0),
                bikes,
                docks,
                1,
                1,
                0,
                "bicycle",
                "",
            ))

    with open(out_dir / "shared_mobility_stations.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "system_id",
            "provider_id",
            "raw_station_id",
            "name",
            "lat",
            "lon",
            "capacity",
            "vehicles_available",
            "docks_available",
            "is_renting",
            "is_returning",
            "is_virtual",
            "form_factors",
            "last_reported",
        ])
        w.writerows(gbfs_rows)

    manifest = {
        "region_id": region_id,
        "calendar_horizon": {
            "epoch_start": epoch_start.isoformat(),
            "num_days": NUM_DAYS,
        },
        "counts": {
            "stations": len(stations),
            "stops": len(stops),
            "agencies": len(agencies),
            "routes": len(routes),
            "services": len(services),
            "line_patterns": len(patterns),
            "trips": len(trips_out),
            "footpaths": len(footpaths),
            "shared_mobility_stations": len(gbfs_rows),
        },
    }
    (out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    return manifest["counts"]


def main() -> int:
    parser = argparse.ArgumentParser(description="Clean a configured transit region into unified CSV datasets.")
    parser.add_argument("--region-id", required=True)
    parser.add_argument("--regions-file", type=Path, default=Path("./regions/regions.json"))
    parser.add_argument("--raw-dir", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--epoch-start", type=str, default=dt.date.today().isoformat())
    args = parser.parse_args()

    reg_doc = json.loads(args.regions_file.read_text(encoding="utf-8"))
    region = next((r for r in reg_doc.get("regions", []) if r["id"] == args.region_id), None)
    if region is None:
        raise SystemExit(f"region {args.region_id} not found in {args.regions_file}")

    epoch_start = dt.date.fromisoformat(args.epoch_start)
    summary = clean_region(region, args.raw_dir, args.out_dir, epoch_start)
    print(json.dumps({"region": args.region_id, **summary}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
