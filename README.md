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
- **Python** 3.12+ *(optional — only needed to re-run the dataset cleaning scripts)*

### 1. Clone the repository

```bash
git clone https://github.com/Thinking-Dragon/umstieg.git
cd umstieg
```

### 2. Install dependencies and start the web app

A prebuilt Swiss station index (`web/public/data/locations.json`) is included in the repository so the frontend works immediately without downloading raw transit feeds.

```bash
cd web
npm install
npm start
```

Open `http://localhost:4200` in your browser. Allow location access when prompted to default the origin to your current position, or type any Swiss station (such as `Zürich HB` and `Genève`) to explore multimodal trips.

### 3. Build for production

```bash
cd web
npm run build
```

Production bundles are written to `web/dist/umstieg-web`.

### 4. Connecting a routing backend

By default, `RoutingService` (`web/src/app/services/routing.service.ts`) returns realistic mock multimodal itineraries so the UI can be developed and tested standalone. To connect a live routing engine implementing `POST /api/v1/routes`, set `useMockBackend = false` in `web/src/app/services/routing.service.ts` and configure a proxy or CORS for `apiEndpoint`.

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