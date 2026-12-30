from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import urllib.request
from pathlib import Path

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
    parser = argparse.ArgumentParser(description="Download configured regional transit datasets.")
    parser.add_argument("--raw-dir", type=Path, default=Path("./datasets/raw"))
    parser.add_argument("--regions-file", type=Path, default=Path("./regions/regions.json"))
    parser.add_argument("--workers", type=int, default=6)
    parser.add_argument("--region", action="append", default=[])
    args = parser.parse_args()

    reg_doc = json.loads(args.regions_file.read_text(encoding="utf-8"))
    regions = reg_doc.get("regions", [])
    if args.region:
        wanted = {r.strip() for r in args.region if r.strip()}
        regions = [r for r in regions if r["id"] in wanted]
    raw_dir: Path = args.raw_dir

    tasks: list[tuple[str, Path, bool, bool]] = []
    for reg in regions:
        rid = reg["id"]
        reg_gtfs_dir = raw_dir / "regions" / rid / "gtfs"
        reg_gtfs_dir.mkdir(parents=True, exist_ok=True)
        for feed in reg.get("gtfsFeeds", []):
            fid = feed["id"]
            url = feed["url"]
            primary = bool(feed.get("primary", False))
            tasks.append((url, reg_gtfs_dir / f"{fid}.zip", True, primary))

    region_names = ", ".join(r.get("name", r["id"]) for r in regions)
    print(f"[Fetch] Downloading {len(tasks)} GTFS feeds ({region_names})...", flush=True)
    failures: list[str] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
        future_map = {
            pool.submit(download_file, u, p, vz): (u, p, prim)
            for u, p, vz, prim in tasks
        }
        for fut in concurrent.futures.as_completed(future_map):
            url, path, primary = future_map[fut]
            try:
                name, size = fut.result()
                print(f"[Fetch] OK {name} ({size / 1_048_576:.2f} MB)", flush=True)
            except Exception as exc:
                print(f"[Fetch] FAIL {path.name}: {exc}", flush=True)
                if primary:
                    failures.append(f"{path.name}: {exc}")

    if failures:
        raise RuntimeError(f"primary feeds failed: {failures}")

    for reg in regions:
        rid = reg["id"]
        for gbfs in reg.get("gbfsFeeds", []):
            gid = gbfs["id"]
            url = gbfs["url"]
            subfeeds = set(gbfs["subfeeds"]) if gbfs.get("subfeeds") else None
            out_dir = raw_dir / "regions" / rid / "gbfs" / gid
            try:
                count = fetch_gbfs(url, out_dir, subfeeds)
                print(f"[Fetch] OK {rid} GBFS {gid} ({count} subfeeds)", flush=True)
            except Exception as exc:
                print(f"[Fetch] warning: {rid} GBFS {gid} failed: {exc}", flush=True)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
