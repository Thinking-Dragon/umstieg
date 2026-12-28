from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import urllib.request
from pathlib import Path

SWISS_GTFS_FEEDS = [
    "mdb-3619",
    "mdb-2053",
]

MONTREAL_GTFS_FEEDS = [
    "mdb-2126",
    "tld-6691",
    "mdb-748",
    "mdb-751",
    "mdb-3190",
    "mdb-741",
    "mdb-742",
    "mdb-743",
    "mdb-744",
    "mdb-750",
    "mdb-752",
    "mdb-753",
    "mdb-754",
    "mdb-755",
    "mdb-2142",
    "tld-5630",
    "tld-5722",
    "tld-6692",
    "mdb-735",
]

USER_AGENT = "umstieg-ingest/1.0"


def fetch_bytes(url: str, timeout: int = 120) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.read()


def download_file(url: str, dest: Path, verify_zip: bool = False) -> tuple[str, int]:
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_name(f".{dest.name}.tmp.{os.getpid()}")
    last_err: Exception | None = None
    for _ in range(2):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
            total = 0
            with urllib.request.urlopen(req, timeout=180) as resp, open(tmp, "wb") as out:
                first = True
                while True:
                    chunk = resp.read(262144)
                    if not chunk:
                        break
                    if first:
                        first = False
                        if verify_zip and not chunk.startswith(b"PK"):
                            raise ValueError(f"invalid zip header from {url}")
                    out.write(chunk)
                    total += len(chunk)
            if total == 0:
                raise ValueError(f"empty response from {url}")
            os.replace(tmp, dest)
            return dest.name, total
        except Exception as exc:
            last_err = exc
            if tmp.exists():
                tmp.unlink(missing_ok=True)
    raise RuntimeError(f"failed to download {url}: {last_err}")


def fetch_gbfs(gbfs_url: str, out_dir: Path, feed_names: set[str] | None = None) -> int:
    out_dir.mkdir(parents=True, exist_ok=True)
    raw = fetch_bytes(gbfs_url, timeout=60)
    (out_dir / "gbfs.json").write_bytes(raw)
    doc = json.loads(raw.decode("utf-8"))
    data = doc.get("data", {})
    feeds: list[dict] = []
    if isinstance(data, dict):
        if "feeds" in data and isinstance(data["feeds"], list):
            feeds = data["feeds"]
        else:
            for lang in ("en", "fr", "de"):
                if lang in data and isinstance(data[lang], dict) and "feeds" in data[lang]:
                    feeds = data[lang]["feeds"]
                    break
            if not feeds:
                for val in data.values():
                    if isinstance(val, dict) and "feeds" in val:
                        feeds = val["feeds"]
                        break
    downloaded = 0
    for item in feeds:
        name = item.get("name", "")
        url = item.get("url", "")
        if not name or not url:
            continue
        if feed_names is not None and name not in feed_names:
            continue
        try:
            download_file(url, out_dir / f"{name}.json", verify_zip=False)
            downloaded += 1
        except Exception as exc:
            print(f"[GBFS] warning: {name} failed: {exc}", flush=True)
    return downloaded


def main() -> int:
    parser = argparse.ArgumentParser(description="Download Swiss and Greater Montreal transit datasets.")
    parser.add_argument("--raw-dir", type=Path, default=Path("./datasets/raw"))
    parser.add_argument("--workers", type=int, default=6)
    args = parser.parse_args()

    raw_dir: Path = args.raw_dir
    (raw_dir / "gtfs").mkdir(parents=True, exist_ok=True)
    (raw_dir / "gtfs_rt").mkdir(parents=True, exist_ok=True)
    (raw_dir / "gbfs").mkdir(parents=True, exist_ok=True)
    (raw_dir / "montreal" / "gtfs").mkdir(parents=True, exist_ok=True)
    (raw_dir / "montreal" / "gbfs").mkdir(parents=True, exist_ok=True)

    catalog_path = raw_dir / "catalog.json"
    if not catalog_path.exists():
        catalog_path.write_text("[]", encoding="utf-8")

    tasks: list[tuple[str, Path, bool]] = []
    for fid in SWISS_GTFS_FEEDS:
        tasks.append((f"https://files.mobilitydatabase.org/{fid}/latest.zip", raw_dir / "gtfs" / f"{fid}.zip", True))
    for fid in MONTREAL_GTFS_FEEDS:
        tasks.append((f"https://files.mobilitydatabase.org/{fid}/latest.zip", raw_dir / "montreal" / "gtfs" / f"{fid}.zip", True))

    print(f"[Fetch] Downloading {len(tasks)} GTFS feeds (Switzerland + Greater Montreal)...", flush=True)
    failures: list[str] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
        future_map = {pool.submit(download_file, u, p, vz): (u, p) for u, p, vz in tasks}
        for fut in concurrent.futures.as_completed(future_map):
            url, path = future_map[fut]
            try:
                name, size = fut.result()
                print(f"[Fetch] OK {name} ({size / 1_048_576:.2f} MB)", flush=True)
            except Exception as exc:
                print(f"[Fetch] FAIL {path.name}: {exc}", flush=True)
                if path.stem in ("mdb-3619", "mdb-2126"):
                    failures.append(f"{path.name}: {exc}")

    if failures:
        raise RuntimeError(f"primary feeds failed: {failures}")

    try:
        n_ch = fetch_gbfs(
            "https://www.sharedmobility.ch/gbfs.json",
            raw_dir / "gbfs" / "gbfs-sharedmobility.ch",
            {"providers", "system_information", "station_information", "station_status", "free_bike_status"},
        )
        print(f"[Fetch] OK Swiss GBFS ({n_ch} subfeeds)", flush=True)
    except Exception as exc:
        print(f"[Fetch] warning: Swiss GBFS failed: {exc}", flush=True)

    try:
        n_mtl = fetch_gbfs(
            "https://gbfs.velobixi.com/gbfs/gbfs.json",
            raw_dir / "montreal" / "gbfs" / "gbfs-Bixi_MTL",
            {"system_information", "station_information", "station_status"},
        )
        print(f"[Fetch] OK BIXI Montreal GBFS ({n_mtl} subfeeds)", flush=True)
    except Exception as exc:
        print(f"[Fetch] warning: BIXI GBFS failed: {exc}", flush=True)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
