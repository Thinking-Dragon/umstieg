import type {
  ExpressionSpecification,
  LayerSpecification,
  SourceSpecification,
  StyleSpecification,
} from 'maplibre-gl';
import type { RegionConfig } from '../../models/location.model';

export type MapStyleMode = 'simple' | 'realistic' | 'satellite';

export interface MapStyleOptions {
  isDark: boolean;
  mode: MapStyleMode;
  regions: RegionConfig[];
  terrainEnabled: boolean;
  lod2Active: boolean;
}

interface MapPalette {
  bg: string;
  landuse: string;
  park: string;
  parkOutline: string;
  wood: string;
  water: string;
  waterOutline: string;
  waterway: string;
  boundary: string;
  ink: string;
  shadow: string;
  roadCasing: string;
  path: string;
  minor: string;
  major: string;
  motorway: string;
  rail: string;
  buildingFlat: string;
  bldgLow: string;
  bldgMid: string;
  bldgTall: string;
  bldgSky: string;
  roofCap: string;
  roofRim: string;
  roadLabel: string;
  placeSub: string;
  placeMain: string;
  waterLabel: string;
  halo: string;
  lightColor: string;
  lightIntensity: number;
  lightPos: [number, number, number];
}

const AWS_TERRARIUM_URL =
  'https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png';
const EOX_S2_2016_URL =
  'https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless_3857/default/GoogleMapsCompatible/{z}/{y}/{x}.jpg';
const USGS_NAIP_URL =
  'https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/tile/{z}/{y}/{x}';
const OVERTURE_BUILDINGS_PMTILES =
  'pmtiles://https://overturemaps-extras-us-west-2.s3.amazonaws.com/tiles/2026-12-16.0/buildings.pmtiles';

const LABEL_EXPR: ExpressionSpecification = [
  'coalesce',
  ['get', 'name:latin'],
  ['get', 'name_en'],
  ['get', 'name'],
];

const SIMPLE_LIGHT: MapPalette = {
  bg: '#f1f4f0',
  landuse: '#e7eee8',
  park: '#93e2ac',
  parkOutline: '#56b878',
  wood: '#79d697',
  water: '#68cef2',
  waterOutline: '#38a6d4',
  waterway: '#57c2ea',
  boundary: '#5e6f82',
  ink: '#4a5875',
  shadow: 'rgba(46, 58, 86, 0.16)',
  roadCasing: '#cbd5df',
  path: '#cbd6cf',
  minor: '#ffffff',
  major: '#ffffff',
  motorway: '#ffecb8',
  rail: '#7a8da6',
  buildingFlat: '#fbe2d4',
  bldgLow: '#ffe4b8',
  bldgMid: '#ffb8a3',
  bldgTall: '#8ddbcf',
  bldgSky: '#9fb9fa',
  roofCap: '#ffffff',
  roofRim: '#52607d',
  roadLabel: '#36435e',
  placeSub: '#475778',
  placeMain: '#202a42',
  waterLabel: '#1a6a91',
  halo: 'rgba(255, 255, 255, 0.94)',
  lightColor: '#fffdf8',
  lightIntensity: 0.64,
  lightPos: [1.4, 210, 34],
};

const SIMPLE_DARK: MapPalette = {
  bg: '#151926',
  landuse: '#1b2033',
  park: '#1b4a40',
  parkOutline: '#369980',
  wood: '#163d34',
  water: '#0f3352',
  waterOutline: '#2976b0',
  waterway: '#16456b',
  boundary: '#536287',
  ink: '#0c0f1a',
  shadow: 'rgba(6, 8, 16, 0.42)',
  roadCasing: '#0b0e18',
  path: '#313a57',
  minor: '#252d47',
  major: '#323d5e',
  motorway: '#4c4f75',
  rail: '#59678c',
  buildingFlat: '#2f3550',
  bldgLow: '#574a66',
  bldgMid: '#754b5c',
  bldgTall: '#2a5e69',
  bldgSky: '#475e99',
  roofCap: '#7d92c7',
  roofRim: '#0e1220',
  roadLabel: '#dde4f7',
  placeSub: '#b8c4e3',
  placeMain: '#f5f7ff',
  waterLabel: '#72c5f2',
  halo: 'rgba(18, 22, 34, 0.92)',
  lightColor: '#e6efff',
  lightIntensity: 0.62,
  lightPos: [1.4, 210, 34],
};

const REALISTIC_LIGHT: MapPalette = {
  bg: '#ecece6',
  landuse: '#e4e5dc',
  park: '#c7dfb5',
  parkOutline: '#9ec08a',
  wood: '#b6d4a4',
  water: '#8fc5e8',
  waterOutline: '#6ba5cc',
  waterway: '#82bce2',
  boundary: '#7e8794',
  ink: '#636d7a',
  shadow: 'rgba(20, 28, 38, 0.22)',
  roadCasing: '#c7ccd4',
  path: '#d7d5cb',
  minor: '#ffffff',
  major: '#fcfaf5',
  motorway: '#f7d694',
  rail: '#788292',
  buildingFlat: '#ddd8ce',
  bldgLow: '#dfd9cf',
  bldgMid: '#d5d0c7',
  bldgTall: '#c3ccd6',
  bldgSky: '#aebdcb',
  roofCap: '#b8b0a4',
  roofRim: '#6d7580',
  roadLabel: '#2c3542',
  placeSub: '#434d5c',
  placeMain: '#18202c',
  waterLabel: '#2b678c',
  halo: 'rgba(255, 255, 255, 0.92)',
  lightColor: '#fff6e8',
  lightIntensity: 0.68,
  lightPos: [1.5, 200, 38],
};

const REALISTIC_DARK: MapPalette = {
  bg: '#121720',
  landuse: '#181f2b',
  park: '#1b3129',
  parkOutline: '#2a4c3f',
  wood: '#162922',
  water: '#0d263d',
  waterOutline: '#1d4d73',
  waterway: '#133754',
  boundary: '#495569',
  ink: '#090d14',
  shadow: 'rgba(2, 6, 14, 0.5)',
  roadCasing: '#0b0f17',
  path: '#2b3445',
  minor: '#232c3d',
  major: '#2e3a4f',
  motorway: '#474f66',
  rail: '#546178',
  buildingFlat: '#252e3f',
  bldgLow: '#2b3547',
  bldgMid: '#333f54',
  bldgTall: '#394b63',
  bldgSky: '#445c7a',
  roofCap: '#506480',
  roofRim: '#111621',
  roadLabel: '#e2e8f0',
  placeSub: '#cbd5e1',
  placeMain: '#f8fafc',
  waterLabel: '#7dd3fc',
  halo: 'rgba(12, 17, 26, 0.92)',
  lightColor: '#c8dcff',
  lightIntensity: 0.58,
  lightPos: [1.5, 215, 32],
};

function computeDynamicLight(
  isDark: boolean,
  mode: MapStyleMode,
  p: MapPalette,
): { anchor: 'viewport' | 'map'; color: string; intensity: number; position: [number, number, number] } {
  if (mode === 'simple') {
    return {
      anchor: 'viewport',
      color: p.lightColor,
      intensity: p.lightIntensity,
      position: p.lightPos,
    };
  }
  const hour = new Date().getHours();
  if (isDark) {
    return {
      anchor: 'map',
      color: '#bfd6ff',
      intensity: 0.52,
      position: [1.5, 225, 34],
    };
  }
  if (hour >= 6 && hour < 10) {
    return {
      anchor: 'map',
      color: '#ffe8cc',
      intensity: 0.72,
      position: [1.6, 110, 48],
    };
  }
  if (hour >= 16 && hour < 20) {
    return {
      anchor: 'map',
      color: '#ffdcb8',
      intensity: 0.74,
      position: [1.6, 255, 52],
    };
  }
  return {
    anchor: 'map',
    color: '#fffaf2',
    intensity: 0.66,
    position: [1.4, 195, 34],
  };
}

function buildSkySpec(isDark: boolean, mode: MapStyleMode): StyleSpecification['sky'] {
  if (mode === 'simple') {
    return undefined;
  }
  if (isDark) {
    return {
      'sky-color': '#0b1324',
      'sky-horizon-blend': 0.55,
      'horizon-color': '#1e2c45',
      'horizon-fog-blend': 0.65,
      'fog-color': '#121926',
      'fog-ground-blend': 0.5,
      'atmosphere-blend': ['interpolate', ['linear'], ['zoom'], 0, 0.85, 6, 0.7, 12, 0.45],
    };
  }
  return {
    'sky-color': mode === 'satellite' ? '#5e9ae0' : '#7cb5ec',
    'sky-horizon-blend': 0.5,
    'horizon-color': mode === 'satellite' ? '#d4e6f7' : '#e6eff8',
    'horizon-fog-blend': 0.6,
    'fog-color': mode === 'satellite' ? '#cfe0ee' : '#e8eef2',
    'fog-ground-blend': 0.45,
    'atmosphere-blend': ['interpolate', ['linear'], ['zoom'], 0, 0.9, 6, 0.75, 12, 0.5],
  };
}

function buildOvertureBuildingLayers(
  isDark: boolean,
  mode: MapStyleMode,
  lod2Active: boolean,
): LayerSpecification[] {
  const heightExpr: ExpressionSpecification = [
    'max',
    3.5,
    [
      'coalesce',
      ['to-number', ['get', 'height']],
      ['*', ['coalesce', ['to-number', ['get', 'num_floors']], 3], 3.4],
      10.2,
    ],
  ];
  const minHeightExpr: ExpressionSpecification = [
    'max',
    0,
    [
      'coalesce',
      ['to-number', ['get', 'min_height']],
      ['*', ['coalesce', ['to-number', ['get', 'min_floor']], 0], 3.4],
      0,
    ],
  ];
  const facadeTopExpr: ExpressionSpecification = [
    'max',
    minHeightExpr,
    ['-', heightExpr, 0.5],
  ];
  const roofTopExpr: ExpressionSpecification = ['+', heightExpr, 0.45];

  const materialFallback: ExpressionSpecification = isDark
    ? [
        'match',
        ['coalesce', ['get', 'facade_material'], ''],
        'glass',
        '#3e5c7a',
        'brick',
        '#573d3a',
        'stone',
        '#474b54',
        'concrete',
        '#3b4454',
        'wood',
        '#4f4338',
        'metal',
        '#425266',
        [
          'step',
          heightExpr,
          '#2d3748',
          14,
          '#354257',
          32,
          '#3f516b',
          70,
          '#4b6382',
        ],
      ]
    : [
        'match',
        ['coalesce', ['get', 'facade_material'], ''],
        'glass',
        '#a8c4d9',
        'brick',
        '#c99684',
        'stone',
        '#d6d0c4',
        'concrete',
        '#cfd3d6',
        'wood',
        '#c9b399',
        'metal',
        '#b8c4cf',
        [
          'step',
          heightExpr,
          '#e3ddd2',
          14,
          '#d8d2c7',
          32,
          '#c5ced8',
          70,
          '#aec0d1',
        ],
      ];

  const facadeColorExpr: ExpressionSpecification = [
    'coalesce',
    ['get', 'facade_color'],
    materialFallback,
  ];

  const roofColorExpr: ExpressionSpecification = [
    'coalesce',
    ['get', 'roof_color'],
    isDark
      ? [
          'match',
          ['coalesce', ['get', 'roof_material'], ''],
          'tile',
          '#663b33',
          'metal',
          '#4d5f73',
          'slate',
          '#333c4a',
          '#46546b',
        ]
      : [
          'match',
          ['coalesce', ['get', 'roof_material'], ''],
          'tile',
          '#b5634b',
          'metal',
          '#8e9aa8',
          'slate',
          '#66707d',
          'copper',
          '#6b9e8d',
          '#c4bbb0',
        ],
  ];

  const extrusionOpacity = mode === 'satellite' ? 0.62 : 0.94;
  const maxZoom = lod2Active ? 15.2 : 24;

  return [
    {
      id: 'overture-building-shadow',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.5,
      maxzoom: maxZoom,
      filter: [
        'all',
        ['!=', ['get', 'is_underground'], true],
        ['!=', ['get', 'has_parts'], true],
      ],
      paint: {
        'fill-extrusion-color': isDark ? '#05080f' : '#2c3645',
        'fill-extrusion-height': 0.5,
        'fill-extrusion-base': 0,
        'fill-extrusion-opacity': mode === 'satellite' ? 0.2 : 0.18,
      },
    },
    {
      id: 'overture-building-3d',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.2,
      maxzoom: maxZoom,
      filter: [
        'all',
        ['!=', ['get', 'is_underground'], true],
        ['!=', ['get', 'has_parts'], true],
      ],
      paint: {
        'fill-extrusion-color': facadeColorExpr,
        'fill-extrusion-height': facadeTopExpr,
        'fill-extrusion-base': minHeightExpr,
        'fill-extrusion-opacity': extrusionOpacity,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    {
      id: 'overture-building-roof',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 14,
      maxzoom: maxZoom,
      filter: [
        'all',
        ['!=', ['get', 'is_underground'], true],
        ['!=', ['get', 'has_parts'], true],
      ],
      paint: {
        'fill-extrusion-color': roofColorExpr,
        'fill-extrusion-height': roofTopExpr,
        'fill-extrusion-base': facadeTopExpr,
        'fill-extrusion-opacity': extrusionOpacity,
        'fill-extrusion-vertical-gradient': false,
      },
    },
    {
      id: 'overture-building-part-3d',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building_part',
      minzoom: 13.2,
      maxzoom: maxZoom,
      filter: ['!=', ['get', 'is_underground'], true],
      paint: {
        'fill-extrusion-color': facadeColorExpr,
        'fill-extrusion-height': facadeTopExpr,
        'fill-extrusion-base': minHeightExpr,
        'fill-extrusion-opacity': extrusionOpacity,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    {
      id: 'overture-building-part-roof',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building_part',
      minzoom: 14,
      maxzoom: maxZoom,
      filter: ['!=', ['get', 'is_underground'], true],
      paint: {
        'fill-extrusion-color': roofColorExpr,
        'fill-extrusion-height': roofTopExpr,
        'fill-extrusion-base': facadeTopExpr,
        'fill-extrusion-opacity': extrusionOpacity,
        'fill-extrusion-vertical-gradient': false,
      },
    },
  ];
}

function buildSatelliteBaseLayers(
  isDark: boolean,
  regions: RegionConfig[],
  sources: Record<string, SourceSpecification>,
): LayerSpecification[] {
  const layers: LayerSpecification[] = [];
  const brightnessMax = isDark ? 0.68 : 1.0;
  const satAdjust = isDark ? -0.18 : 0.06;

  sources['satellite-global'] = {
    type: 'raster',
    tiles: [EOX_S2_2016_URL],
    tileSize: 256,
    maxzoom: 14,
    attribution:
      'Sentinel-2 cloudless 2016 by EOX IT Services GmbH (CC BY 4.0)',
  };

  layers.push({
    id: 'satellite-global-layer',
    type: 'raster',
    source: 'satellite-global',
    paint: {
      'raster-brightness-max': brightnessMax,
      'raster-saturation': satAdjust,
      'raster-fade-duration': 200,
    },
  });

  sources['aerial-us-naip'] = {
    type: 'raster',
    tiles: [USGS_NAIP_URL],
    tileSize: 256,
    minzoom: 11,
    maxzoom: 16,
    bounds: [-125, 24, -66, 50],
    attribution: 'USGS The National Map (Public Domain)',
  };

  layers.push({
    id: 'aerial-us-naip-layer',
    type: 'raster',
    source: 'aerial-us-naip',
    minzoom: 11,
    paint: {
      'raster-brightness-max': brightnessMax,
      'raster-saturation': satAdjust,
      'raster-fade-duration': 200,
    },
  });

  for (const region of regions) {
    const aerial = region.aerialImagery;
    if (!aerial?.url) {
      continue;
    }
    const [minLat, maxLat, minLon, maxLon] = region.bbox;
    const srcId = `aerial-${region.id.toLowerCase().replace(/[^a-z0-9-]/g, '-')}`;
    sources[srcId] = {
      type: 'raster',
      tiles: [aerial.url],
      tileSize: aerial.tileSize || 256,
      minzoom: aerial.minZoom ?? 11,
      maxzoom: aerial.maxZoom ?? 19,
      bounds: [minLon, minLat, maxLon, maxLat],
      attribution: aerial.attribution,
    };
    layers.push({
      id: `${srcId}-layer`,
      type: 'raster',
      source: srcId,
      minzoom: aerial.minZoom ?? 11,
      paint: {
        'raster-brightness-max': brightnessMax,
        'raster-saturation': satAdjust,
        'raster-fade-duration': 200,
      },
    });
  }

  return layers;
}

export function buildUmstiegMapStyle(
  input: boolean | MapStyleOptions,
): StyleSpecification {
  const opts: MapStyleOptions =
    typeof input === 'boolean'
      ? {
          isDark: input,
          mode: 'simple',
          regions: [],
          terrainEnabled: false,
          lod2Active: false,
        }
      : input;

  const { isDark, mode, regions, terrainEnabled, lod2Active } = opts;

  const p =
    mode === 'simple'
      ? isDark
        ? SIMPLE_DARK
        : SIMPLE_LIGHT
      : isDark
        ? REALISTIC_DARK
        : REALISTIC_LIGHT;

  const sources: Record<string, SourceSpecification> = {
    openmaptiles: {
      type: 'vector',
      url: 'https://tiles.openfreemap.org/planet',
    },
  };

  if (mode !== 'simple') {
    sources['terrain-dem'] = {
      type: 'raster-dem',
      tiles: [AWS_TERRARIUM_URL],
      tileSize: 256,
      maxzoom: 15,
      encoding: 'terrarium',
      attribution: 'Terrain © Mapzen / AWS Open Data',
    };
    sources['hillshade-dem'] = {
      type: 'raster-dem',
      tiles: [AWS_TERRARIUM_URL],
      tileSize: 256,
      maxzoom: 15,
      encoding: 'terrarium',
    };
    sources['overture-buildings'] = {
      type: 'vector',
      url: OVERTURE_BUILDINGS_PMTILES,
      attribution: '© Overture Maps Foundation (ODbL)',
    };
  }

  const layers: LayerSpecification[] = [
    {
      id: 'background',
      type: 'background',
      paint: { 'background-color': mode === 'satellite' ? '#0b1622' : p.bg },
    },
  ];

  if (mode === 'satellite') {
    layers.push(...buildSatelliteBaseLayers(isDark, regions, sources));
    layers.push({
      id: 'terrain-hillshade',
      type: 'hillshade',
      source: 'hillshade-dem',
      minzoom: 5,
      maxzoom: 15,
      paint: {
        'hillshade-exaggeration': 0.25,
        'hillshade-shadow-color': '#060c14',
        'hillshade-highlight-color': '#ffffff',
        'hillshade-accent-color': '#1e293b',
      },
    });
  } else {
    layers.push(
      {
        id: 'landuse-residential',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'landuse',
        filter: ['in', ['get', 'class'], ['literal', ['residential', 'commercial', 'industrial']]],
        paint: {
          'fill-color': p.landuse,
          'fill-opacity': mode === 'realistic' ? 0.6 : 0.72,
        },
      },
      {
        id: 'landcover-wood',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'landcover',
        filter: ['in', ['get', 'class'], ['literal', ['wood', 'forest']]],
        paint: {
          'fill-color': p.wood,
          'fill-opacity': mode === 'realistic' ? 0.55 : 0.72,
        },
      },
      {
        id: 'landuse-park',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'park',
        paint: {
          'fill-color': p.park,
          'fill-opacity': mode === 'realistic' ? 0.65 : 0.88,
        },
      },
      {
        id: 'landuse-park-outline',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'park',
        minzoom: 12,
        paint: {
          'line-color': p.parkOutline,
          'line-width': mode === 'realistic' ? 0.8 : 1.1,
          'line-opacity': mode === 'realistic' ? 0.45 : 0.6,
        },
      },
    );

    if (mode === 'realistic') {
      layers.push({
        id: 'terrain-hillshade',
        type: 'hillshade',
        source: 'hillshade-dem',
        minzoom: 5,
        maxzoom: 16,
        paint: {
          'hillshade-exaggeration': isDark ? 0.42 : 0.34,
          'hillshade-shadow-color': isDark ? '#05080f' : '#3a4659',
          'hillshade-highlight-color': isDark ? '#3a4a63' : '#fffdf8',
          'hillshade-accent-color': isDark ? '#1a2333' : '#8b95a5',
        },
      });
    }

    layers.push(
      {
        id: 'water',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'water',
        paint: {
          'fill-color': p.water,
        },
      },
      {
        id: 'water-outline',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'water',
        minzoom: 10,
        paint: {
          'line-color': p.waterOutline,
          'line-width': ['interpolate', ['linear'], ['zoom'], 10, 0.8, 16, 1.4],
          'line-opacity': mode === 'realistic' ? 0.55 : 0.78,
        },
      },
      {
        id: 'waterway',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'waterway',
        paint: {
          'line-color': p.waterway,
          'line-width': ['interpolate', ['linear'], ['zoom'], 8, 0.8, 15, 3.2],
        },
      },
    );
  }

  const isSat = mode === 'satellite';
  const roadOpacity = isSat ? 0.34 : 1;

  layers.push(
    {
      id: 'boundary-admin',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'boundary',
      filter: ['<=', ['get', 'admin_level'], 4],
      paint: {
        'line-color': isSat ? 'rgba(255, 255, 255, 0.5)' : p.boundary,
        'line-width': ['interpolate', ['linear'], ['zoom'], 4, 0.8, 10, 1.4],
        'line-dasharray': [3, 2],
        'line-opacity': 0.55,
      },
    },
    {
      id: 'road-path',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 14,
      filter: ['in', ['get', 'class'], ['literal', ['path', 'track', 'footway']]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': isSat ? 'rgba(255, 255, 255, 0.35)' : p.path,
        'line-width': ['interpolate', ['linear'], ['zoom'], 14, 0.8, 18, 2.2],
        'line-dasharray': [2, 2],
      },
    },
    {
      id: 'road-minor-casing',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 13,
      filter: ['in', ['get', 'class'], ['literal', ['minor', 'service']]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': p.roadCasing,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 13, 1.6, 17, 9.2],
        'line-opacity': isSat ? 0.18 : 0.82,
      },
    },
    {
      id: 'road-minor',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 13,
      filter: ['in', ['get', 'class'], ['literal', ['minor', 'service']]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': isSat ? 'rgba(255, 255, 255, 0.55)' : p.minor,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 13, 0.9, 17, 6.8],
        'line-opacity': roadOpacity,
      },
    },
    {
      id: 'road-major-casing',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 9,
      filter: ['in', ['get', 'class'], ['literal', ['primary', 'secondary', 'tertiary']]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': p.roadCasing,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 9, 1.6, 16, 13.5],
        'line-opacity': isSat ? 0.28 : 0.88,
      },
    },
    {
      id: 'road-major',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 9,
      filter: ['in', ['get', 'class'], ['literal', ['primary', 'secondary', 'tertiary']]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': isSat ? 'rgba(255, 250, 235, 0.72)' : p.major,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 9, 0.9, 16, 10.5],
        'line-opacity': isSat ? 0.45 : 1,
      },
    },
    {
      id: 'road-motorway-casing',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 6,
      filter: ['in', ['get', 'class'], ['literal', ['motorway', 'trunk']]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': p.roadCasing,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 6, 1.8, 16, 17],
        'line-opacity': isSat ? 0.35 : 0.92,
      },
    },
    {
      id: 'road-motorway',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 6,
      filter: ['in', ['get', 'class'], ['literal', ['motorway', 'trunk']]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': p.motorway,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 6, 1.0, 16, 13.5],
        'line-opacity': isSat ? 0.52 : 1,
      },
    },
    {
      id: 'transit-rail',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'transportation',
      minzoom: 10,
      filter: ['==', ['get', 'class'], 'rail'],
      paint: {
        'line-color': isSat ? 'rgba(226, 232, 240, 0.65)' : p.rail,
        'line-width': ['interpolate', ['linear'], ['zoom'], 10, 0.9, 16, 2.1],
        'line-dasharray': [4, 2],
        'line-opacity': 0.78,
      },
    },
  );

  if (mode === 'simple') {
    const buildingColorExpr: ExpressionSpecification = [
      'step',
      ['coalesce', ['get', 'render_height'], 10],
      p.bldgLow,
      14,
      p.bldgMid,
      30,
      p.bldgTall,
      65,
      p.bldgSky,
    ];
    const heightExpr: ExpressionSpecification = [
      'interpolate',
      ['linear'],
      ['zoom'],
      13.8,
      0,
      14.5,
      ['max', 4, ['coalesce', ['get', 'render_height'], 10]],
    ];
    const baseExpr: ExpressionSpecification = [
      'interpolate',
      ['linear'],
      ['zoom'],
      13.8,
      0,
      14.5,
      ['coalesce', ['get', 'render_min_height'], 0],
    ];
    const roofRimBaseExpr: ExpressionSpecification = [
      'max',
      baseExpr,
      ['-', heightExpr, 0.6],
    ];
    const roofCapHeightExpr: ExpressionSpecification = ['+', heightExpr, 0.35];

    layers.push(
      {
        id: 'building-2d',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 12,
        maxzoom: 14.3,
        paint: {
          'fill-color': p.buildingFlat,
          'fill-outline-color': p.ink,
          'fill-opacity': ['interpolate', ['linear'], ['zoom'], 12, 0.65, 13.8, 0.9, 14.3, 0],
        },
      },
      {
        id: 'building-ground-shadow',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 13.8,
        paint: {
          'fill-color': p.shadow,
          'fill-translate': [2.8, 3.6],
          'fill-opacity': 0.95,
        },
      },
      {
        id: 'building-3d',
        type: 'fill-extrusion',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 13.8,
        filter: ['!=', ['get', 'hide_3d'], true],
        paint: {
          'fill-extrusion-color': buildingColorExpr,
          'fill-extrusion-height': roofRimBaseExpr,
          'fill-extrusion-base': baseExpr,
          'fill-extrusion-opacity': 0.96,
          'fill-extrusion-vertical-gradient': false,
        },
      },
      {
        id: 'building-3d-roof-rim',
        type: 'fill-extrusion',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 13.8,
        filter: ['!=', ['get', 'hide_3d'], true],
        paint: {
          'fill-extrusion-color': p.roofRim,
          'fill-extrusion-height': heightExpr,
          'fill-extrusion-base': roofRimBaseExpr,
          'fill-extrusion-opacity': 0.96,
          'fill-extrusion-vertical-gradient': false,
        },
      },
      {
        id: 'building-3d-roof-cap',
        type: 'fill-extrusion',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 13.8,
        filter: ['!=', ['get', 'hide_3d'], true],
        paint: {
          'fill-extrusion-color': p.roofCap,
          'fill-extrusion-height': roofCapHeightExpr,
          'fill-extrusion-base': heightExpr,
          'fill-extrusion-opacity': 0.97,
          'fill-extrusion-vertical-gradient': false,
        },
      },
    );
  } else {
    if (mode === 'realistic') {
      layers.push({
        id: 'building-2d-fallback',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 12,
        maxzoom: 13.6,
        paint: {
          'fill-color': p.buildingFlat,
          'fill-outline-color': p.ink,
          'fill-opacity': ['interpolate', ['linear'], ['zoom'], 12, 0.55, 13.2, 0.85, 13.6, 0],
        },
      });
    }
    layers.push(...buildOvertureBuildingLayers(isDark, mode, lod2Active));
  }

  const labelText = isSat ? '#ffffff' : p.roadLabel;
  const labelSub = isSat ? '#e2e8f0' : p.placeSub;
  const labelMain = isSat ? '#ffffff' : p.placeMain;
  const labelWater = isSat ? '#bae6fd' : p.waterLabel;
  const labelHalo = isSat ? 'rgba(8, 13, 22, 0.88)' : p.halo;

  layers.push(
    {
      id: 'water-label',
      type: 'symbol',
      source: 'openmaptiles',
      'source-layer': 'water_name',
      minzoom: 7,
      layout: {
        'text-field': LABEL_EXPR,
        'text-font': ['Noto Sans Bold'],
        'text-size': ['interpolate', ['linear'], ['zoom'], 7, 10, 14, 13],
        'text-letter-spacing': 0.08,
        'text-padding': 6,
      },
      paint: {
        'text-color': labelWater,
        'text-halo-color': labelHalo,
        'text-halo-width': 2.2,
      },
    },
    {
      id: 'road-label-major',
      type: 'symbol',
      source: 'openmaptiles',
      'source-layer': 'transportation_name',
      minzoom: 12.8,
      filter: [
        'in',
        ['get', 'class'],
        ['literal', ['motorway', 'trunk', 'primary', 'secondary', 'tertiary']],
      ],
      layout: {
        'symbol-placement': 'line',
        'text-field': LABEL_EXPR,
        'text-font': ['Noto Sans Bold'],
        'text-size': ['interpolate', ['linear'], ['zoom'], 12.8, 10, 17, 12.5],
        'text-max-angle': 28,
        'text-padding': 6,
      },
      paint: {
        'text-color': labelText,
        'text-halo-color': labelHalo,
        'text-halo-width': 2.2,
      },
    },
    {
      id: 'road-label-minor',
      type: 'symbol',
      source: 'openmaptiles',
      'source-layer': 'transportation_name',
      minzoom: 14.8,
      filter: ['in', ['get', 'class'], ['literal', ['minor', 'street', 'pedestrian', 'service']]],
      layout: {
        'symbol-placement': 'line',
        'text-field': LABEL_EXPR,
        'text-font': ['Noto Sans Bold'],
        'text-size': ['interpolate', ['linear'], ['zoom'], 14.8, 9.5, 18, 12],
        'text-max-angle': 28,
        'text-padding': 6,
      },
      paint: {
        'text-color': labelText,
        'text-halo-color': labelHalo,
        'text-halo-width': 2,
      },
    },
    {
      id: 'place-neighbourhood',
      type: 'symbol',
      source: 'openmaptiles',
      'source-layer': 'place',
      minzoom: 11.5,
      maxzoom: 16,
      filter: ['in', ['get', 'class'], ['literal', ['suburb', 'neighbourhood', 'quarter']]],
      layout: {
        'text-field': LABEL_EXPR,
        'text-font': ['Noto Sans Bold'],
        'text-size': ['interpolate', ['linear'], ['zoom'], 11.5, 10.5, 15, 13],
        'text-transform': 'uppercase',
        'text-letter-spacing': 0.06,
        'text-padding': 8,
      },
      paint: {
        'text-color': labelSub,
        'text-halo-color': labelHalo,
        'text-halo-width': 2.2,
      },
    },
    {
      id: 'place-city',
      type: 'symbol',
      source: 'openmaptiles',
      'source-layer': 'place',
      minzoom: 4,
      maxzoom: 14,
      filter: ['in', ['get', 'class'], ['literal', ['city', 'town']]],
      layout: {
        'text-field': LABEL_EXPR,
        'text-font': ['Noto Sans Bold'],
        'text-size': [
          'interpolate',
          ['linear'],
          ['zoom'],
          4,
          10.5,
          10,
          ['case', ['==', ['get', 'class'], 'city'], 14.5, 12],
          14,
          16.5,
        ],
        'text-padding': 8,
      },
      paint: {
        'text-color': labelMain,
        'text-halo-color': labelHalo,
        'text-halo-width': 2.4,
      },
    },
    {
      id: 'place-country',
      type: 'symbol',
      source: 'openmaptiles',
      'source-layer': 'place',
      minzoom: 2,
      maxzoom: 7,
      filter: ['==', ['get', 'class'], 'country'],
      layout: {
        'text-field': LABEL_EXPR,
        'text-font': ['Noto Sans Bold'],
        'text-size': ['interpolate', ['linear'], ['zoom'], 2, 10, 6, 13.5],
        'text-transform': 'uppercase',
        'text-letter-spacing': 0.08,
      },
      paint: {
        'text-color': labelSub,
        'text-halo-color': labelHalo,
        'text-halo-width': 2.2,
      },
    },
  );

  const style: StyleSpecification = {
    version: 8,
    glyphs: 'https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf',
    light: computeDynamicLight(isDark, mode, p),
    sources,
    layers,
  };

  const sky = buildSkySpec(isDark, mode);
  if (sky) {
    style.sky = sky;
  }
  if (mode !== 'simple' && terrainEnabled) {
    style.terrain = {
      source: 'terrain-dem',
      exaggeration: 1.25,
    };
  }

  return style;
}
