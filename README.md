# Umstieg

**Umstieg** is an open-source public transit geo-routing application for multimodal journey planning. Built with Angular, Leaflet, and the [SBB Lyne](https://lyne.sbb.ch/) design system, it combines a clean dataset pipeline for Swiss public transit and shared mobility with a responsive, map-first route planner designed for transfer-pattern routing backends.

## Features

- **Multimodal Transit & Transfer Visualization** — Inspect itineraries combining rail, tram, bus, shared bikes, and walking legs with transfer details, platform chips, and expandable intermediate stops.
- **Fast Station Autocomplete** — Search across 37,236 hub-ranked Swiss transit stations built from cleaned GTFS/GBFS feeds, with automatic browser geolocation defaulting the origin to your current location.
- **Abstract Map Cartography** — Minimalist Leaflet basemap using Esri Light/Dark Gray Canvas tiles with interactive leg focusing, route markers, and collapsible full-map mode.
- **Multi-Form-Factor UX** — Dedicated layouts for desktop (`404px` floating rail), tablet portrait (`344px` rail), mobile portrait (thumb-friendly expandable bottom sheet), and mobile landscape (`316px` compact rail).
- **Automatic Dark & Light Theme** — Follows your operating system's `prefers-color-scheme` preference automatically across SBB Lyne components, UI surfaces, map tiles, and route casings (override with `?theme=dark` or `?theme=light`).
- **Transfer-Pattern Data Pipeline** — Python ETL script (`scripts/clean_datasets.py`) that normalizes raw Mobility Database GTFS, GTFS-Flex, GTFS-RT, and GBFS datasets into a unified schema ready for routing engines.

## Screenshots

### Desktop (Dark & Light Themes)

| Dark Theme | Light Theme |
| :---: | :---: |
| ![Desktop Dark Mode](docs/screenshots/desktop-dark.png) | ![Desktop Light Mode](docs/screenshots/desktop-light.png) |

### Full-Screen Map (Collapsed Panel)

![Collapsed Panel Full Map](docs/screenshots/desktop-fullmap.png)

### Tablet & Mobile Form Factors

| Tablet Portrait | Mobile Portrait (Dark) | Mobile Portrait (Light) |
| :---: | :---: | :---: |
| ![Tablet Portrait](docs/screenshots/tablet-portrait.png) | ![Mobile Portrait Dark](docs/screenshots/mobile-dark.png) | ![Mobile Portrait Light](docs/screenshots/mobile-light.png) |

#### Mobile Landscape

![Mobile Landscape](docs/screenshots/mobile-landscape.png)

## Getting Started

### Prerequisites

- **Node.js** 22+ and **npm**
- **Rust** 1.88+ and **Cargo** *(for the HA routing backend)*
- **Python** 3.12+ *(optional — only needed to re-run the dataset cleaning scripts)*

### 1. Clone the repository

```bash
git clone https://github.com/Thinking-Dragon/umstieg.git
cd umstieg
```

### 2. Run the Angular web app

A prebuilt Swiss station index (`web/public/data/locations.json`) is included in the repository so the frontend works immediately without downloading raw transit feeds.

```bash
cd web
npm install
npm start
```

Open `http://localhost:4200` in your browser. Allow location access when prompted to default the origin to your current position, or type any Swiss station (such as `Zürich HB` and `Genève`) to explore multimodal trips.

### 3. Build and run the HA Rust routing backend

The backend in `backend/` embeds `quorium` for Raft clustering and replicated state, loads the normalized Swiss timetable with memory-mapped CSV parsing and binary snapshots, precomputes a 512-hub Scalable Transfer Pattern index, caches queries across a 64-shard L1 cache + `quorium` L2 store, and exposes the HTTP API via Axum.

```bash
cd backend
cargo run --release -- \
  --http-bind 0.0.0.0:8080 \
  --quorium-bind 127.0.0.1:9100 \
  --clean-dir ../datasets/clean \
  --single-node true
```

To run a 3-node HA cluster, pass `--single-node false --replicas 3 --peers <addr1>,<addr2>,<addr3>` with distinct `--quorium-bind`, `--http-bind`, and `--data-dir` per node.

#### HTTP API Endpoints

- `POST /api/v1/routes` — Multimodal geo-routing (`RouteQueryRequest` -> `RouteQueryResponse`)
- `GET /api/v1/stations/search?q=<query>&limit=<n>` — Ranked station search
- `GET /api/v1/health` — Node health, Raft leader/membership, dataset counts, and cache stats
- `GET /api/v1/cluster/state` — Replicated `ClusterMetadata`
- `POST /api/v1/cluster/invalidate` — Replicate a `cache_epoch` invalidation across the cluster
- `POST /api/v1/cluster/delays` — Replicate live trip delay/cancellation overlays

#### Benchmarks & Tests

```bash
cd backend
cargo test --release --test cluster_and_api_test
cargo run --release --bin bench_routing
```

Measured on the full Swiss dataset (37,236 stations, 1.26M trips, 20.4M stop times):
- **Uncached Transfer Pattern routing (1T)**: `p50 = 45 µs`, `p99 = 175 µs`, `17,872 QPS`
- **Uncached parallel routing (4 threads)**: `p50 = 54 µs`, `45,732 QPS`
- **L1 sharded cache**: `p50 = 155 ns`, `4.62M QPS`
- **Live HTTP `POST /api/v1/routes`**: `p50 = 240 µs`, `p99 = 703 µs`

### 4. Build the frontend for production

```bash
cd web
npm run build
```

Production bundles are written to `web/dist/umstieg-web`.

### 5. Rebuilding the clean transit dataset (optional)

If you have raw Mobility Database feeds under `./datasets/raw`, regenerate the normalized transfer-pattern tables and the web station autocomplete index with:

```bash
python3 scripts/clean_datasets.py
python3 scripts/build_web_locations.py
```

Clean outputs are written to `./datasets/clean` and `web/public/data/locations.json`.

## Project Structure

```text
.
├── backend/                  # HA Rust routing backend (quorium + Transfer Patterns + Axum)
│   ├── src/
│   │   ├── api.rs            # Axum HTTP API
│   │   ├── cache.rs          # 64-shard L1 cache + quorium L2 replication
│   │   ├── cluster.rs        # Quorium Raft cluster & replicated state entities
│   │   ├── engine.rs         # Unified routing engine facade
│   │   ├── loader.rs         # Memory-mapped CSV loader + binary snapshot cache
│   │   ├── model.rs          # CSR transit graph, GeoGrid, and API DTOs
│   │   ├── transfer_patterns.rs # 512-hub Scalable Transfer Pattern engine
│   │   └── bin/bench_routing.rs # Full Swiss dataset performance benchmark
│   └── tests/                # 3-node Quorium HA cluster & HTTP API integration test
├── docs/screenshots/         # Application screenshots
├── scripts/
│   ├── clean_datasets.py     # Normalizes raw GTFS / GBFS feeds for transfer-pattern routing
│   └── build_web_locations.py# Builds hub-ranked station catalog for web autocomplete
└── web/                      # Angular + SBB Lyne + Leaflet frontend
    ├── public/data/          # Prebuilt Swiss station autocomplete catalog
    └── src/app/
        ├── components/       # location-autocomplete, trip-map, trip-summary-panel
        ├── models/           # Location and multimodal routing types
        └── services/         # LocationIndex, Geolocation, Routing, Theme
```

## License

Licensed under the [Apache License 2.0](LICENSE).