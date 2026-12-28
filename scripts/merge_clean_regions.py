import argparse
import csv
import json
import shutil
from pathlib import Path


def count_rows(csv_path: Path) -> int:
    with open(csv_path, "r", encoding="utf-8") as f:
        return sum(1 for _ in f) - 1


def merge_regions(base_dir: Path, add_dir: Path, out_dir: Path) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    for fn in [
        "manifest.json",
        "stations.csv",
        "stops.csv",
        "agencies.csv",
        "routes.csv",
        "services.csv",
        "line_patterns.csv",
        "trips.csv",
        "stop_times.csv",
        "station_footpaths.csv",
        "shared_mobility_stations.csv",
    ]:
        src = base_dir / fn
        if src.exists():
            shutil.copy2(src, out_dir / fn)

    station_off = count_rows(out_dir / "stations.csv")
    stop_off = count_rows(out_dir / "stops.csv")
    agency_off = count_rows(out_dir / "agencies.csv")
    route_off = count_rows(out_dir / "routes.csv")
    service_off = count_rows(out_dir / "services.csv")
    pattern_off = count_rows(out_dir / "line_patterns.csv")
    trip_off = count_rows(out_dir / "trips.csv")

    with open(add_dir / "stations.csv", "r", encoding="utf-8") as src, open(out_dir / "stations.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + station_off)
            w.writerow(row)

    with open(add_dir / "stops.csv", "r", encoding="utf-8") as src, open(out_dir / "stops.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + stop_off)
            row[1] = str(int(row[1]) + station_off)
            w.writerow(row)

    with open(add_dir / "agencies.csv", "r", encoding="utf-8") as src, open(out_dir / "agencies.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + agency_off)
            w.writerow(row)

    with open(add_dir / "routes.csv", "r", encoding="utf-8") as src, open(out_dir / "routes.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + route_off)
            row[1] = str(int(row[1]) + agency_off)
            w.writerow(row)

    with open(add_dir / "services.csv", "r", encoding="utf-8") as src, open(out_dir / "services.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + service_off)
            w.writerow(row)

    with open(add_dir / "line_patterns.csv", "r", encoding="utf-8") as src, open(out_dir / "line_patterns.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + pattern_off)
            row[1] = str(int(row[1]) + route_off)
            row[5] = ";".join(str(int(x) + station_off) for x in row[5].split(";") if x)
            w.writerow(row)

    with open(add_dir / "trips.csv", "r", encoding="utf-8") as src, open(out_dir / "trips.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + trip_off)
            row[1] = str(int(row[1]) + route_off)
            row[2] = str(int(row[2]) + pattern_off)
            row[3] = str(int(row[3]) + service_off)
            w.writerow(row)

    with open(add_dir / "stop_times.csv", "r", encoding="utf-8") as src, open(out_dir / "stop_times.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + trip_off)
            row[2] = str(int(row[2]) + station_off)
            row[3] = str(int(row[3]) + stop_off)
            w.writerow(row)

    with open(add_dir / "station_footpaths.csv", "r", encoding="utf-8") as src, open(out_dir / "station_footpaths.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            row[0] = str(int(row[0]) + station_off)
            row[1] = str(int(row[1]) + station_off)
            w.writerow(row)

    with open(add_dir / "shared_mobility_stations.csv", "r", encoding="utf-8") as src, open(out_dir / "shared_mobility_stations.csv", "a", encoding="utf-8", newline="") as dst:
        r = csv.reader(src)
        w = csv.writer(dst)
        next(r, None)
        for row in r:
            w.writerow(row)

    stats = {
        "stations": count_rows(out_dir / "stations.csv"),
        "stops": count_rows(out_dir / "stops.csv"),
        "agencies": count_rows(out_dir / "agencies.csv"),
        "routes": count_rows(out_dir / "routes.csv"),
        "services": count_rows(out_dir / "services.csv"),
        "line_patterns": count_rows(out_dir / "line_patterns.csv"),
        "trips": count_rows(out_dir / "trips.csv"),
        "footpaths": count_rows(out_dir / "station_footpaths.csv"),
        "shared_mobility_stations": count_rows(out_dir / "shared_mobility_stations.csv"),
    }
    return stats


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-dir", type=Path, required=True)
    parser.add_argument("--add-dir", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()
    stats = merge_regions(args.base_dir, args.add_dir, args.out_dir)
    print(json.dumps(stats, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
