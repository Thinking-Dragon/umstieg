import argparse
import csv
import datetime as dt
import io
import json
import math
import zipfile
from collections import defaultdict
from pathlib import Path

EPOCH_START = dt.date(2026, 12, 13)
NUM_DAYS = 384

MTL_LAT_MIN = 44.85
MTL_LAT_MAX = 46.45
MTL_LON_MIN = -74.75
MTL_LON_MAX = -72.55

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

FEEDS_ORDER = [
    ("mdb-2126", "stm"),
    ("tld-6691", "rem"),
    ("mdb-748", "exo_trains"),
    ("mdb-3190", "stl"),
    ("mdb-751", "rtl"),
    ("mdb-741", "exo"),
    ("mdb-742", "exo"),
    ("mdb-743", "exo"),
    ("mdb-744", "exo"),
    ("mdb-750", "exo"),
    ("mdb-752", "exo"),
    ("mdb-753", "exo"),
    ("mdb-754", "exo"),
    ("mdb-755", "exo"),
    ("mdb-2142", "exo"),
    ("tld-5630", "regional"),
    ("tld-5722", "regional"),
    ("tld-6692", "regional"),
    ("mdb-735", "via"),
]


def haversine_m(lat1: float, lon1: float, lat2: float, lon2: float) -> float:
    r = 6371000.0
    p1 = math.radians(lat1)
    p2 = math.radians(lat2)
    dp = math.radians(lat2 - lat1)
    dl = math.radians(lon2 - lon1)
    a = math.sin(dp * 0.5) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl * 0.5) ** 2
    return 2.0 * r * math.asin(min(1.0, math.sqrt(a)))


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


def map_mode(raw_type: str, role: str) -> str:
    try:
        rt = int((raw_type or "").strip())
    except ValueError:
        rt = 3
    if role == "rem" or rt == 0 or (900 <= rt < 1000):
        return "tram"
    if rt == 1 or (400 <= rt < 500):
        return "metro"
    if rt == 2 or (100 <= rt < 200):
        if role == "via":
            return "intercity_rail"
        return "suburban_rail"
    if rt == 4 or (1000 <= rt < 1100):
        return "ferry"
    if rt == 3 or (700 <= rt < 800):
        return "bus"
    if 200 <= rt < 300:
        return "coach"
    return "bus"


def normalize_color(raw: str, mode: str, role: str) -> str:
    c = (raw or "").strip().lstrip("#").upper()
    if c == "FFD900" or c == "FFD100":
        return "C99700"
    if len(c) == 6 and all(ch in "0123456789ABCDEF" for ch in c):
        return c
    if role == "rem":
        return "73A400"
    if mode == "metro":
        return "0095E6"
    if mode == "intercity_rail":
        return "DC0018"
    if mode == "suburban_rail":
        return "1E3A8A"
    return "D97706"


def clean_station_name(name: str, role: str) -> str:
    s = " ".join((name or "").strip().split())
    if role == "stm" and s.startswith("STATION ") and s == s.upper():
        words = s.split(" ")
        fixed = []
        for w in words:
            if w in ("UQAM", "HEC", "CHUM", "REM"):
                fixed.append(w)
            elif "-" in w:
                fixed.append("-".join(p if p in ("UQAM", "HEC") else p.capitalize() for p in w.split("-")))
            else:
                fixed.append(w.capitalize())
        s = " ".join(fixed)
    return s


def build_service_bitsets(zf: zipfile.ZipFile) -> dict[str, int]:
    names = set(zf.namelist())
    svc_bits: dict[str, int] = defaultdict(int)
    weekdays = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]

    if "calendar.txt" in names:
        with zf.open("calendar.txt") as f:
            for r in csv.DictReader(io.TextIOWrapper(f, encoding="utf-8-sig")):
                sid = (r.get("service_id") or "").strip()
                sd = parse_ymd(r.get("start_date", ""))
                ed = parse_ymd(r.get("end_date", ""))
                if not sid or not sd or not ed:
                    continue
                dow_mask = [r.get(d, "0").strip() == "1" for d in weekdays]
                cur = max(sd, EPOCH_START)
                end = min(ed, EPOCH_START + dt.timedelta(days=NUM_DAYS - 1))
                bits = svc_bits[sid]
                while cur <= end:
                    if dow_mask[cur.weekday()]:
                        bits |= 1 << (cur - EPOCH_START).days
                    cur += dt.timedelta(days=1)
                svc_bits[sid] = bits

    if "calendar_dates.txt" in names:
        with zf.open("calendar_dates.txt") as f:
            for r in csv.DictReader(io.TextIOWrapper(f, encoding="utf-8-sig")):
                sid = (r.get("service_id") or "").strip()
                d = parse_ymd(r.get("date", ""))
                et = (r.get("exception_type") or "").strip()
                if not sid or not d:
                    continue
                off = (d - EPOCH_START).days
                if 0 <= off < NUM_DAYS:
                    if et == "1":
                        svc_bits[sid] |= 1 << off
                    elif et == "2":
                        svc_bits[sid] &= ~(1 << off)

    return svc_bits


def clean_montreal(raw_dir: Path, out_dir: Path) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    gtfs_dir = raw_dir / "gtfs"

    stations = []
    stops = []
    agencies = []
    routes = []
    services_hex: list[str] = []
    service_hex_to_id: dict[str, int] = {}
    line_patterns = []
    pattern_key_to_id: dict[tuple, int] = {}
    trips = []

    st_file = open(out_dir / "stop_times.csv", "w", encoding="utf-8", newline="")
    st_writer = csv.writer(st_file)
    st_writer.writerow(["trip_id", "stop_seq", "station_id", "stop_id", "arrival_s", "departure_s", "pickup_type", "drop_off_type"])

    spatial_buckets: dict[tuple[int, int], list[int]] = defaultdict(list)

    def register_station(name: str, lat: float, lon: float, min_transfer: int, role: str) -> int:
        gx = int(math.floor(lat / 0.002))
        gy = int(math.floor(lon / 0.002))
        norm = name.lower().replace("station ", "").replace("métro ", "").replace("metro ", "").replace("gare ", "").strip()
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                for sid in spatial_buckets.get((gx + dx, gy + dy), ()):
                    ex = stations[sid]
                    dist = haversine_m(lat, lon, ex["lat"], ex["lon"])
                    if dist <= 35.0:
                        return sid
                    if dist <= 130.0:
                        ex_norm = ex["name"].lower().replace("station ", "").replace("métro ", "").replace("metro ", "").replace("gare ", "").strip()
                        if norm and ex_norm and (norm == ex_norm or norm in ex_norm or ex_norm in norm):
                            return sid
        sid = len(stations)
        stations.append(
            {
                "station_id": sid,
                "name": name,
                "lat": lat,
                "lon": lon,
                "default_min_transfer_s": min_transfer,
                "modes_mask": 0,
            }
        )
        spatial_buckets[(gx, gy)].append(sid)
        return sid

    def intern_service(bits: int) -> int:
        if bits == 0:
            bits = (1 << 60) - 1
        hx = f"{bits:096x}"
        existing = service_hex_to_id.get(hx)
        if existing is not None:
            return existing
        sid = len(services_hex)
        services_hex.append(hx)
        service_hex_to_id[hx] = sid
        return sid

    total_stop_times = 0

    for fid, role in FEEDS_ORDER:
        zp = gtfs_dir / f"{fid}.zip"
        if not zp.exists():
            continue
        with zipfile.ZipFile(zp) as zf:
            names = set(zf.namelist())
            if not {"stops.txt", "routes.txt", "trips.txt", "stop_times.txt"}.issubset(names):
                continue

            svc_bits_map = build_service_bitsets(zf)

            raw_agency_to_id: dict[str, int] = {}
            default_agency_id = len(agencies)
            if "agency.txt" in names:
                with zf.open("agency.txt") as f:
                    for r in csv.DictReader(io.TextIOWrapper(f, encoding="utf-8-sig")):
                        aid = len(agencies)
                        raw_aid = (r.get("agency_id") or "").strip()
                        agencies.append(
                            (
                                aid,
                                fid,
                                raw_aid or fid,
                                (r.get("agency_name") or fid).strip(),
                                (r.get("agency_timezone") or "America/Montreal").strip(),
                            )
                        )
                        raw_agency_to_id[raw_aid] = aid
            if not raw_agency_to_id:
                agencies.append((default_agency_id, fid, fid, fid, "America/Montreal"))

            raw_parents: dict[str, dict] = {}
            raw_stops_rows: list[dict] = []
            with zf.open("stops.txt") as f:
                for r in csv.DictReader(io.TextIOWrapper(f, encoding="utf-8-sig")):
                    try:
                        lat = float((r.get("stop_lat") or "").strip())
                        lon = float((r.get("stop_lon") or "").strip())
                    except ValueError:
                        continue
                    if not (MTL_LAT_MIN <= lat <= MTL_LAT_MAX and MTL_LON_MIN <= lon <= MTL_LON_MAX):
                        continue
                    r["_lat"] = lat
                    r["_lon"] = lon
                    lt = (r.get("location_type") or "0").strip()
                    if lt == "1":
                        raw_parents[(r.get("stop_id") or "").strip()] = r
                    elif lt in ("", "0"):
                        raw_stops_rows.append(r)

            parent_to_station: dict[str, int] = {}
            for pid, pr in raw_parents.items():
                pname = clean_station_name(pr.get("stop_name", ""), role)
                min_xfer = 180 if role in ("stm", "rem", "exo_trains") else 120
                parent_to_station[pid] = register_station(pname, pr["_lat"], pr["_lon"], min_xfer, role)

            raw_stop_to_ids: dict[str, tuple[int, int]] = {}
            for r in raw_stops_rows:
                raw_sid = (r.get("stop_id") or "").strip()
                if not raw_sid:
                    continue
                ps = (r.get("parent_station") or "").strip()
                sname = clean_station_name(r.get("stop_name", ""), role)
                if ps and ps in parent_to_station:
                    station_id = parent_to_station[ps]
                else:
                    min_xfer = 180 if role in ("stm", "rem", "exo_trains") else 120
                    station_id = register_station(sname, r["_lat"], r["_lon"], min_xfer, role)
                stop_id = len(stops)
                platform = (r.get("platform_code") or "").strip()
                if not platform and "Quai" in sname:
                    platform = sname.split("Quai")[-1].strip(" :#-")
                stops.append(
                    (
                        stop_id,
                        station_id,
                        sname,
                        f"{r['_lat']:.7f}",
                        f"{r['_lon']:.7f}",
                        platform,
                        (r.get("wheelchair_boarding") or "").strip(),
                    )
                )
                raw_stop_to_ids[raw_sid] = (stop_id, station_id)

            raw_route_to_info: dict[str, tuple[int, str]] = {}
            with zf.open("routes.txt") as f:
                for r in csv.DictReader(io.TextIOWrapper(f, encoding="utf-8-sig")):
                    raw_rid = (r.get("route_id") or "").strip()
                    if not raw_rid:
                        continue
                    raw_aid = (r.get("agency_id") or "").strip()
                    aid = raw_agency_to_id.get(raw_aid, default_agency_id)
                    mode = map_mode(r.get("route_type", "3"), role)
                    short_name = (r.get("route_short_name") or "").strip()
                    long_name = (r.get("route_long_name") or "").strip()
                    if role == "stm" and mode == "metro":
                        if short_name == "1":
                            short_name = "M1 Verte"
                        elif short_name == "2":
                            short_name = "M2 Orange"
                        elif short_name == "4":
                            short_name = "M4 Jaune"
                        elif short_name == "5":
                            short_name = "M5 Bleue"
                    elif role == "rem":
                        short_name = f"REM {short_name}" if short_name else "REM"
                    elif role == "exo_trains":
                        short_name = f"exo {short_name}" if short_name else "exo"
                    elif not short_name:
                        short_name = long_name[:18]
                    color = normalize_color(r.get("route_color", ""), mode, role)
                    rid = len(routes)
                    routes.append((rid, aid, fid, raw_rid, short_name, long_name, mode, (r.get("route_type") or "3").strip(), color))
                    raw_route_to_info[raw_rid] = (rid, mode)

            raw_trip_meta: dict[str, tuple[int, str, int, str, str, str]] = {}
            with zf.open("trips.txt") as f:
                for r in csv.DictReader(io.TextIOWrapper(f, encoding="utf-8-sig")):
                    raw_tid = (r.get("trip_id") or "").strip()
                    raw_rid = (r.get("route_id") or "").strip()
                    if not raw_tid or raw_rid not in raw_route_to_info:
                        continue
                    rid, mode = raw_route_to_info[raw_rid]
                    raw_svc = (r.get("service_id") or "").strip()
                    bits = svc_bits_map.get(raw_svc, 0)
                    if bits == 0 and role != "rtl":
                        continue
                    svc_id = intern_service(bits)
                    raw_trip_meta[raw_tid] = (
                        rid,
                        mode,
                        svc_id,
                        (r.get("direction_id") or "0").strip() or "0",
                        (r.get("trip_headsign") or "").strip(),
                        (r.get("trip_short_name") or "").strip(),
                    )

            trip_rows: dict[str, list[tuple[int, int, int, int, int, str, str]]] = defaultdict(list)
            with zf.open("stop_times.txt") as f:
                for r in csv.DictReader(io.TextIOWrapper(f, encoding="utf-8-sig")):
                    raw_tid = (r.get("trip_id") or "").strip()
                    if raw_tid not in raw_trip_meta:
                        continue
                    raw_sid = (r.get("stop_id") or "").strip()
                    if raw_sid not in raw_stop_to_ids:
                        continue
                    arr_s = parse_gtfs_time(r.get("arrival_time", ""))
                    dep_s = parse_gtfs_time(r.get("departure_time", ""))
                    if arr_s is None and dep_s is None:
                        continue
                    if arr_s is None:
                        arr_s = dep_s
                    if dep_s is None:
                        dep_s = arr_s
                    try:
                        seq = int((r.get("stop_sequence") or "0").strip())
                    except ValueError:
                        seq = 0
                    stop_id, station_id = raw_stop_to_ids[raw_sid]
                    trip_rows[raw_tid].append(
                        (
                            seq,
                            station_id,
                            stop_id,
                            arr_s,
                            dep_s,
                            (r.get("pickup_type") or "0").strip() or "0",
                            (r.get("drop_off_type") or "0").strip() or "0",
                        )
                    )

            for raw_tid, rows in trip_rows.items():
                if len(rows) < 2:
                    continue
                rows.sort(key=lambda x: x[0])
                rid, mode, svc_id, dir_id, headsign, tshort = raw_trip_meta[raw_tid]
                st_tuple = tuple(x[1] for x in rows)
                pkey = (rid, dir_id, mode, st_tuple)
                pid = pattern_key_to_id.get(pkey)
                if pid is None:
                    pid = len(line_patterns)
                    pattern_key_to_id[pkey] = pid
                    line_patterns.append((pid, rid, dir_id, mode, len(st_tuple), ";".join(str(x) for x in st_tuple)))
                mode_bit = 1 << MODE_BITS.get(mode, 13)
                for st_id in st_tuple:
                    stations[st_id]["modes_mask"] |= mode_bit

                tid = len(trips)
                trips.append((tid, rid, pid, svc_id, dir_id, headsign, tshort, "", "", 0, fid, raw_tid, raw_tid))
                for idx_seq, (_, station_id, stop_id, arr_s, dep_s, pu, do) in enumerate(rows, start=1):
                    st_writer.writerow([tid, idx_seq, station_id, stop_id, arr_s, dep_s, pu, do])
                total_stop_times += len(rows)

    st_file.close()

    with open(out_dir / "stations.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["station_id", "name", "lat", "lon", "didok", "sloid", "in_switzerland", "default_min_transfer_s", "modes_mask"])
        for st in stations:
            w.writerow([st["station_id"], st["name"], f"{st['lat']:.7f}", f"{st['lon']:.7f}", "", "", 0, st["default_min_transfer_s"], st["modes_mask"]])

    with open(out_dir / "stops.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["stop_id", "station_id", "name", "lat", "lon", "platform_code", "wheelchair_boarding"])
        w.writerows(stops)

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
        for sid, hx in enumerate(services_hex):
            cnt = bin(int(hx, 16)).count("1")
            w.writerow([sid, EPOCH_START.isoformat(), (EPOCH_START + dt.timedelta(days=NUM_DAYS - 1)).isoformat(), cnt, hx])

    with open(out_dir / "line_patterns.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["line_pattern_id", "route_id", "direction_id", "mode", "stop_count", "station_ids", "pickup_types", "drop_off_types"])
        for pid, rid, dir_id, mode, scnt, sids in line_patterns:
            zeros = ";".join(["0"] * scnt)
            w.writerow([pid, rid, dir_id, mode, scnt, sids, zeros, zeros])

    with open(out_dir / "trips.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["trip_id", "route_id", "line_pattern_id", "service_id", "direction_id", "headsign", "short_name", "bikes_allowed", "wheelchair_accessible", "is_frequency_based", "feed_id", "raw_trip_id", "original_trip_id"])
        w.writerows(trips)

    fp_buckets: dict[tuple[int, int], list[int]] = defaultdict(list)
    for st in stations:
        gx = int(math.floor(st["lat"] / 0.005))
        gy = int(math.floor(st["lon"] / 0.005))
        fp_buckets[(gx, gy)].append(st["station_id"])

    footpaths: dict[tuple[int, int], tuple[int, int]] = {}
    for st in stations:
        u = st["station_id"]
        gx = int(math.floor(st["lat"] / 0.005))
        gy = int(math.floor(st["lon"] / 0.005))
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                for v in fp_buckets.get((gx + dx, gy + dy), ()):
                    if u == v:
                        continue
                    dist = haversine_m(st["lat"], st["lon"], stations[v]["lat"], stations[v]["lon"])
                    if dist <= 450.0:
                        walk_s = max(60, int(round(dist / 1.15)) + 45)
                        footpaths[(u, v)] = (walk_s, int(round(dist)))

    with open(out_dir / "station_footpaths.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["from_station_id", "to_station_id", "min_transfer_s", "distance_m", "source"])
        for (u, v), (ws, dm) in sorted(footpaths.items()):
            w.writerow([u, v, ws, dm, "spatial_walk"])

    bixi_rows = []
    bixi_info = raw_dir / "gbfs" / "gbfs-Bixi_MTL" / "station_information.json"
    bixi_stat = raw_dir / "gbfs" / "gbfs-Bixi_MTL" / "station_status.json"
    if bixi_info.exists():
        info_data = json.loads(bixi_info.read_text(encoding="utf-8"))
        stat_map = {}
        if bixi_stat.exists():
            for s in json.loads(bixi_stat.read_text(encoding="utf-8")).get("data", {}).get("stations", []):
                stat_map[str(s.get("station_id", ""))] = s
        for st in info_data.get("data", {}).get("stations", []):
            rsid = str(st.get("station_id", ""))
            ss = stat_map.get(rsid, {})
            bixi_rows.append(
                [
                    "gbfs-Bixi_MTL",
                    "BIXI Montréal",
                    rsid,
                    st.get("name", "BIXI Station"),
                    f"{float(st.get('lat', 0.0)):.7f}",
                    f"{float(st.get('lon', 0.0)):.7f}",
                    st.get("capacity", ""),
                    ss.get("num_bikes_available", 4),
                    ss.get("num_docks_available", 4),
                    ss.get("is_renting", 1),
                    ss.get("is_returning", 1),
                    0,
                    "bicycle",
                    ss.get("last_reported", 0),
                ]
            )

    with open(out_dir / "shared_mobility_stations.csv", "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["system_id", "provider_id", "raw_station_id", "name", "lat", "lon", "capacity", "vehicles_available", "docks_available", "is_renting", "is_returning", "is_virtual", "form_factors", "last_reported"])
        w.writerows(bixi_rows)

    summary = {
        "stations": len(stations),
        "stops": len(stops),
        "agencies": len(agencies),
        "routes": len(routes),
        "services": len(services_hex),
        "line_patterns": len(line_patterns),
        "trips": len(trips),
        "stop_times": total_stop_times,
        "footpaths": len(footpaths),
        "shared_mobility_stations": len(bixi_rows),
    }
    (out_dir / "manifest.json").write_text(
        json.dumps(
            {
                "calendar_horizon": {
                    "epoch_start": EPOCH_START.isoformat(),
                    "horizon_end": (EPOCH_START + dt.timedelta(days=NUM_DAYS - 1)).isoformat(),
                    "num_days": NUM_DAYS,
                },
                "counts": summary,
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    return summary


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--raw-dir", type=Path, default=Path("datasets/raw/montreal"))
    parser.add_argument("--out-dir", type=Path, default=Path("datasets/clean_montreal"))
    args = parser.parse_args()
    summary = clean_montreal(args.raw_dir, args.out_dir)
    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
