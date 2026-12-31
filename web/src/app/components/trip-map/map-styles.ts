import type {
  ExpressionSpecification,
  LayerSpecification,
  SourceSpecification,
  StyleSpecification,
} from 'maplibre-gl';

interface MapPalette {
  bg: string;
  landuse: string;
  park: string;
  parkOutline: string;
  wood: string;
  water: string;
  waterShore: string;
  waterOutline: string;
  waterway: string;
  boundary: string;
  ink: string;
  roadCasing: string;
  path: string;
  minor: string;
  major: string;
  motorway: string;
  rail: string;
  buildingFlat: string;
  roadLabel: string;
  placeSub: string;
  placeMain: string;
  waterLabel: string;
  halo: string;
}

const AWS_TERRARIUM_URL =
  'https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png';
const OVERTURE_BUILDINGS_PMTILES =
  'pmtiles://https://overturemaps-extras-us-west-2.s3.amazonaws.com/tiles/2026-12-16.0/buildings.pmtiles';

const LABEL_EXPR: ExpressionSpecification = [
  'coalesce',
  ['get', 'name:latin'],
  ['get', 'name_en'],
  ['get', 'name'],
];

const INK_WASH_LIGHT: MapPalette = {
  bg: '#f6f6f3',
  landuse: '#eff0ec',
  park: '#cfe4c8',
  parkOutline: '#8fb38c',
  wood: '#bed8b6',
  water: '#9bc9e2',
  waterShore: '#6ca3c4',
  waterOutline: '#568099',
  waterway: '#87bcd9',
  boundary: '#7b8491',
  ink: '#465261',
  roadCasing: '#b4bcc7',
  path: '#c8cdd4',
  minor: '#ffffff',
  major: '#ffffff',
  motorway: '#f5dfb2',
  rail: '#657080',
  buildingFlat: '#e6e5e0',
  roadLabel: '#2b3440',
  placeSub: '#475261',
  placeMain: '#18202b',
  waterLabel: '#275c7a',
  halo: 'rgba(252, 252, 250, 0.94)',
};

const INK_WASH_DARK: MapPalette = {
  bg: '#1e2736',
  landuse: '#253042',
  park: '#27473c',
  parkOutline: '#3f7360',
  wood: '#213d34',
  water: '#1a3e5e',
  waterShore: '#2c628f',
  waterOutline: '#3d7db0',
  waterway: '#224f75',
  boundary: '#64758f',
  ink: '#121926',
  roadCasing: '#151d2b',
  path: '#3c4a61',
  minor: '#36445c',
  major: '#485a78',
  motorway: '#617294',
  rail: '#7082a1',
  buildingFlat: '#36445c',
  roadLabel: '#edf2f7',
  placeSub: '#d6e0ed',
  placeMain: '#ffffff',
  waterLabel: '#8cd8ff',
  halo: 'rgba(20, 28, 42, 0.9)',
};

function computeSolarAngles(lat: number, lon: number): { azimuthDeg: number; elevationDeg: number } {
  const now = new Date();
  const startOfYear = Date.UTC(now.getUTCFullYear(), 0, 0);
  const dayOfYear = Math.floor((now.getTime() - startOfYear) / 86_400_000);
  const utcHours = now.getUTCHours() + now.getUTCMinutes() / 60;
  const solarTime = (((utcHours + lon / 15) % 24) + 24) % 24;
  const hourAngleDeg = (solarTime - 12) * 15;
  const declDeg = -23.44 * Math.cos(((2 * Math.PI) / 365) * (dayOfYear + 10));

  const latRad = (lat * Math.PI) / 180;
  const declRad = (declDeg * Math.PI) / 180;
  const haRad = (hourAngleDeg * Math.PI) / 180;

  const sinEl =
    Math.sin(latRad) * Math.sin(declRad) +
    Math.cos(latRad) * Math.cos(declRad) * Math.cos(haRad);
  const rawElDeg = (Math.asin(Math.max(-1, Math.min(1, sinEl))) * 180) / Math.PI;

  const cosEl = Math.max(0.01, Math.cos((rawElDeg * Math.PI) / 180));
  const cosAz = (Math.sin(declRad) - Math.sin(latRad) * sinEl) / (Math.cos(latRad) * cosEl);
  let azDeg = (Math.acos(Math.max(-1, Math.min(1, cosAz))) * 180) / Math.PI;
  if (hourAngleDeg > 0) {
    azDeg = 360 - azDeg;
  }

  const elevationDeg = rawElDeg < 14 ? 28 : Math.min(54, Math.max(20, rawElDeg));
  const azimuthDeg = rawElDeg < 14 ? 225 : azDeg;
  return { azimuthDeg, elevationDeg };
}

export function computeShadowVector(lat = 47.37, lon = 8.54): [number, number] {
  const { azimuthDeg, elevationDeg } = computeSolarAngles(lat, lon);
  const shadowAzRad = (((azimuthDeg + 180) % 360) * Math.PI) / 180;
  const lengthScale = Math.min(1.65, Math.max(0.85, 1.15 / Math.tan((elevationDeg * Math.PI) / 180)));
  return [
    Number((Math.sin(shadowAzRad) * lengthScale).toFixed(3)),
    Number((-Math.cos(shadowAzRad) * lengthScale).toFixed(3)),
  ];
}

export function computeSolarLight(
  isDark: boolean,
  lat = 47.37,
  lon = 8.54,
): { anchor: 'map'; color: string; intensity: number; position: [number, number, number] } {
  const { azimuthDeg, elevationDeg } = computeSolarAngles(lat, lon);
  const polarDeg = Math.round(90 - elevationDeg);
  if (isDark) {
    return {
      anchor: 'map',
      color: '#dceaff',
      intensity: 0.78,
      position: [1.45, Math.round((azimuthDeg + 35) % 360), 38],
    };
  }
  const color = elevationDeg < 28 ? '#ffecd6' : elevationDeg < 40 ? '#fff6ea' : '#ffffff';
  const intensity = elevationDeg < 30 ? 0.74 : 0.68;
  return {
    anchor: 'map',
    color,
    intensity,
    position: [1.45, Math.round(azimuthDeg), polarDeg],
  };
}

function buildSkySpec(isDark: boolean): StyleSpecification['sky'] {
  if (isDark) {
    return {
      'sky-color': '#152238',
      'sky-horizon-blend': 0.55,
      'horizon-color': '#2b3f5e',
      'horizon-fog-blend': 0.62,
      'fog-color': '#1e2838',
      'fog-ground-blend': 0.48,
      'atmosphere-blend': ['interpolate', ['linear'], ['zoom'], 0, 0.82, 6, 0.68, 12, 0.42],
    };
  }
  return {
    'sky-color': '#b8d5eb',
    'sky-horizon-blend': 0.52,
    'horizon-color': '#eff3f6',
    'horizon-fog-blend': 0.6,
    'fog-color': '#f3f5f6',
    'fog-ground-blend': 0.45,
    'atmosphere-blend': ['interpolate', ['linear'], ['zoom'], 0, 0.86, 6, 0.72, 12, 0.46],
  };
}

export const CAST_SHADOW_SCALES: ReadonlyArray<readonly [string, number]> = [
  ['wood-canopy-shadow', 6.5],
  ['overture-shadow-t1a', 4.5],
  ['overture-shadow-t1b', 9.5],
  ['overture-shadow-t2a', 16.5],
  ['overture-shadow-t2b', 24.0],
  ['overture-shadow-t3a', 34.0],
  ['overture-shadow-t3b', 46.0],
  ['overture-shadow-t4', 62.0],
  ['overture-shadow-part-a', 22.0],
  ['overture-shadow-part-b', 42.0],
];

function makeCastShadowLayer(
  id: string,
  sourceLayer: 'building' | 'building_part',
  minzoom: number,
  filter: ExpressionSpecification,
  shadowColor: string,
  sx: number,
  sy: number,
  mult: number,
  opacity: number,
): LayerSpecification {
  return {
    id,
    type: 'fill',
    source: 'overture-buildings',
    'source-layer': sourceLayer,
    minzoom,
    filter,
    paint: {
      'fill-color': shadowColor,
      'fill-translate': [Number((sx * mult).toFixed(2)), Number((sy * mult).toFixed(2))],
      'fill-translate-anchor': 'map',
      'fill-opacity': opacity,
    },
  };
}

function buildInkBuildingLayers(
  isDark: boolean,
  inkColor: string,
  shadowVec: [number, number],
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
    ['-', heightExpr, 0.55],
  ];
  const roofTopExpr: ExpressionSpecification = ['+', heightExpr, 0.45];

  const baseFilter: ExpressionSpecification = [
    'all',
    ['!=', ['get', 'is_underground'], true],
    ['!=', ['get', 'has_parts'], true],
  ];
  const partFilter: ExpressionSpecification = ['!=', ['get', 'is_underground'], true];

  const glassTowerFilter: ExpressionSpecification = [
    'all',
    ['!', ['has', 'facade_color']],
    [
      'any',
      ['==', ['get', 'facade_material'], 'glass'],
      [
        'all',
        ['>=', heightExpr, 42],
        ['!', ['in', ['coalesce', ['get', 'subtype'], ''], ['literal', ['religious', 'civic']]]],
      ],
    ],
  ];

  const metalRoofFilter: ExpressionSpecification = [
    'all',
    ['!', ['has', 'roof_color']],
    [
      'any',
      ['==', ['get', 'roof_material'], 'metal'],
      [
        'in',
        ['coalesce', ['get', 'subtype'], ['get', 'class'], ''],
        ['literal', ['industrial', 'warehouse', 'transportation']],
      ],
    ],
  ];

  const archetypeFacadeExpr: ExpressionSpecification = isDark
    ? [
        'match',
        ['coalesce', ['get', 'subtype'], ['get', 'class'], ''],
        'religious',
        '#5a6475',
        'civic',
        '#546275',
        'education',
        '#545c6e',
        'university',
        '#545c6e',
        'hospital',
        '#4f6275',
        'industrial',
        '#404a59',
        'warehouse',
        '#404a59',
        'transportation',
        '#46556b',
        'commercial',
        '#465870',
        'office',
        '#445a75',
        'retail',
        '#4d5566',
        'residential',
        '#495061',
        'house',
        '#4f5463',
        [
          'step',
          heightExpr,
          '#474f61',
          14,
          '#424f66',
          28,
          '#3e536e',
          55,
          '#3c5a7a',
        ],
      ]
    : [
        'match',
        ['coalesce', ['get', 'subtype'], ['get', 'class'], ''],
        'religious',
        '#ebe6dc',
        'civic',
        '#e6e3db',
        'education',
        '#e8e2d8',
        'university',
        '#e8e2d8',
        'hospital',
        '#e4eaef',
        'industrial',
        '#d6dadf',
        'warehouse',
        '#d6dadf',
        'transportation',
        '#d4dce6',
        'commercial',
        '#dfe3e8',
        'office',
        '#d7e0ea',
        'retail',
        '#e6dfd6',
        'residential',
        '#eeeae2',
        'house',
        '#f2ede4',
        [
          'step',
          heightExpr,
          '#ede9e1',
          14,
          '#e5e1d8',
          28,
          '#d8e0e8',
          55,
          '#c5d5e3',
        ],
      ];

  const materialFacadeExpr: ExpressionSpecification = isDark
    ? [
        'match',
        ['coalesce', ['get', 'facade_material'], ''],
        'glass',
        '#3f5c7d',
        'brick',
        '#694b47',
        'stone',
        '#545c6b',
        'concrete',
        '#465061',
        'plaster',
        '#525869',
        'wood',
        '#5e5146',
        'metal',
        '#4a5a70',
        archetypeFacadeExpr,
      ]
    : [
        'match',
        ['coalesce', ['get', 'facade_material'], ''],
        'glass',
        '#b4cbde',
        'brick',
        '#d4a696',
        'stone',
        '#dfd9ce',
        'concrete',
        '#d8dce0',
        'plaster',
        '#f0ece4',
        'wood',
        '#d6c3ac',
        'metal',
        '#c5cfd9',
        archetypeFacadeExpr,
      ];

  const facadeColorExpr: ExpressionSpecification = [
    'coalesce',
    ['get', 'facade_color'],
    materialFacadeExpr,
  ];

  const archetypeRoofExpr: ExpressionSpecification = isDark
    ? [
        'match',
        ['coalesce', ['get', 'subtype'], ['get', 'class'], ''],
        'religious',
        '#4e6b6b',
        'civic',
        '#546478',
        'industrial',
        '#4a596e',
        'warehouse',
        '#4a596e',
        'transportation',
        '#4d627a',
        'commercial',
        '#506178',
        'office',
        '#4b5e78',
        'house',
        '#7d5850',
        'residential',
        '#75554e',
        [
          'step',
          heightExpr,
          '#75564f',
          18,
          '#5e6473',
          34,
          '#4f627a',
        ],
      ]
    : [
        'match',
        ['coalesce', ['get', 'subtype'], ['get', 'class'], ''],
        'religious',
        '#7f9c94',
        'civic',
        '#95a1ad',
        'industrial',
        '#a5aeb8',
        'warehouse',
        '#a5aeb8',
        'transportation',
        '#94a4b5',
        'commercial',
        '#b5b8bd',
        'office',
        '#9eabba',
        'house',
        '#c9927e',
        'residential',
        '#c79583',
        [
          'step',
          heightExpr,
          '#c79685',
          18,
          '#b5b2ac',
          34,
          '#98a6b5',
        ],
      ];

  const roofColorExpr: ExpressionSpecification = [
    'coalesce',
    ['get', 'roof_color'],
    isDark
      ? [
          'match',
          ['coalesce', ['get', 'roof_material'], ''],
          'tile',
          '#825850',
          'slate',
          '#4d5a6e',
          'metal',
          '#546780',
          'copper',
          '#4d756d',
          'green',
          '#3a5e4c',
          'glass',
          '#4a6d8f',
          archetypeRoofExpr,
        ]
      : [
          'match',
          ['coalesce', ['get', 'roof_material'], ''],
          'tile',
          '#c78c77',
          'slate',
          '#7d8996',
          'metal',
          '#9aa7b5',
          'copper',
          '#78a698',
          'green',
          '#99ba91',
          'glass',
          '#9ec0d9',
          archetypeRoofExpr,
        ],
  ];

  const [sx, sy] = shadowVec;
  const shadowColor = isDark ? '#050912' : '#1b2838';

  return [
    makeCastShadowLayer(
      'overture-shadow-t1a',
      'building',
      13.4,
      baseFilter,
      shadowColor,
      sx,
      sy,
      4.5,
      isDark ? 0.22 : 0.16,
    ),
    makeCastShadowLayer(
      'overture-shadow-t1b',
      'building',
      13.4,
      ['all', baseFilter, ['>=', heightExpr, 8]],
      shadowColor,
      sx,
      sy,
      9.5,
      isDark ? 0.19 : 0.14,
    ),
    makeCastShadowLayer(
      'overture-shadow-t2a',
      'building',
      13.3,
      ['all', baseFilter, ['>=', heightExpr, 16]],
      shadowColor,
      sx,
      sy,
      16.5,
      isDark ? 0.17 : 0.13,
    ),
    makeCastShadowLayer(
      'overture-shadow-t2b',
      'building',
      13.3,
      ['all', baseFilter, ['>=', heightExpr, 24]],
      shadowColor,
      sx,
      sy,
      24.0,
      isDark ? 0.15 : 0.12,
    ),
    makeCastShadowLayer(
      'overture-shadow-t3a',
      'building',
      13.2,
      ['all', baseFilter, ['>=', heightExpr, 42]],
      shadowColor,
      sx,
      sy,
      34.0,
      isDark ? 0.14 : 0.11,
    ),
    makeCastShadowLayer(
      'overture-shadow-t3b',
      'building',
      13.2,
      ['all', baseFilter, ['>=', heightExpr, 65]],
      shadowColor,
      sx,
      sy,
      46.0,
      isDark ? 0.12 : 0.1,
    ),
    makeCastShadowLayer(
      'overture-shadow-t4',
      'building',
      13.2,
      ['all', baseFilter, ['>=', heightExpr, 100]],
      shadowColor,
      sx,
      sy,
      62.0,
      isDark ? 0.11 : 0.09,
    ),
    makeCastShadowLayer(
      'overture-shadow-part-a',
      'building_part',
      13.2,
      ['all', partFilter, ['>=', heightExpr, 24]],
      shadowColor,
      sx,
      sy,
      22.0,
      isDark ? 0.15 : 0.12,
    ),
    makeCastShadowLayer(
      'overture-shadow-part-b',
      'building_part',
      13.2,
      ['all', partFilter, ['>=', heightExpr, 55]],
      shadowColor,
      sx,
      sy,
      42.0,
      isDark ? 0.12 : 0.1,
    ),
    {
      id: 'overture-building-shadow',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.5,
      filter: baseFilter,
      paint: {
        'fill-extrusion-color': isDark ? '#080e18' : '#24303e',
        'fill-extrusion-height': 0.45,
        'fill-extrusion-base': 0,
        'fill-extrusion-opacity': isDark ? 0.22 : 0.15,
      },
    },
    {
      id: 'overture-building-ink-footprint',
      type: 'line',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.2,
      filter: baseFilter,
      paint: {
        'line-color': inkColor,
        'line-width': 1.0,
        'line-opacity': isDark ? 0.52 : 0.42,
      },
    },
    {
      id: 'overture-building-3d',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.2,
      filter: ['all', baseFilter, ['!', glassTowerFilter]],
      paint: {
        'fill-extrusion-color': facadeColorExpr,
        'fill-extrusion-height': facadeTopExpr,
        'fill-extrusion-base': minHeightExpr,
        'fill-extrusion-opacity': 0.96,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    {
      id: 'overture-building-glass-3d',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.2,
      filter: ['all', baseFilter, glassTowerFilter],
      paint: {
        'fill-extrusion-pattern': 'tex-glass-curtain',
        'fill-extrusion-height': facadeTopExpr,
        'fill-extrusion-base': minHeightExpr,
        'fill-extrusion-opacity': 0.96,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    {
      id: 'overture-building-roof',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.8,
      filter: ['all', baseFilter, ['!', metalRoofFilter]],
      paint: {
        'fill-extrusion-color': roofColorExpr,
        'fill-extrusion-height': roofTopExpr,
        'fill-extrusion-base': facadeTopExpr,
        'fill-extrusion-opacity': 0.96,
        'fill-extrusion-vertical-gradient': false,
      },
    },
    {
      id: 'overture-building-metal-roof',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building',
      minzoom: 13.8,
      filter: ['all', baseFilter, metalRoofFilter],
      paint: {
        'fill-extrusion-pattern': 'tex-roof-metal',
        'fill-extrusion-height': roofTopExpr,
        'fill-extrusion-base': facadeTopExpr,
        'fill-extrusion-opacity': 0.96,
        'fill-extrusion-vertical-gradient': false,
      },
    },
    {
      id: 'overture-building-part-3d',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building_part',
      minzoom: 13.2,
      filter: ['all', partFilter, ['!', glassTowerFilter]],
      paint: {
        'fill-extrusion-color': facadeColorExpr,
        'fill-extrusion-height': facadeTopExpr,
        'fill-extrusion-base': minHeightExpr,
        'fill-extrusion-opacity': 0.96,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    {
      id: 'overture-building-part-glass-3d',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building_part',
      minzoom: 13.2,
      filter: ['all', partFilter, glassTowerFilter],
      paint: {
        'fill-extrusion-pattern': 'tex-glass-curtain',
        'fill-extrusion-height': facadeTopExpr,
        'fill-extrusion-base': minHeightExpr,
        'fill-extrusion-opacity': 0.96,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    {
      id: 'overture-building-part-roof',
      type: 'fill-extrusion',
      source: 'overture-buildings',
      'source-layer': 'building_part',
      minzoom: 13.8,
      filter: partFilter,
      paint: {
        'fill-extrusion-color': roofColorExpr,
        'fill-extrusion-height': roofTopExpr,
        'fill-extrusion-base': facadeTopExpr,
        'fill-extrusion-opacity': 0.96,
        'fill-extrusion-vertical-gradient': false,
      },
    },
  ];
}

export function buildUmstiegMapStyle(
  isDark: boolean,
  lat = 47.37,
  lon = 8.54,
): StyleSpecification {
  const p = isDark ? INK_WASH_DARK : INK_WASH_LIGHT;
  const shadowVec = computeShadowVector(lat, lon);

  const sources: Record<string, SourceSpecification> = {
    openmaptiles: {
      type: 'vector',
      url: 'https://tiles.openfreemap.org/planet',
    },
    'terrain-dem': {
      type: 'raster-dem',
      tiles: [AWS_TERRARIUM_URL],
      tileSize: 256,
      maxzoom: 15,
      encoding: 'terrarium',
      attribution: 'Terrain © Mapzen / AWS Open Data',
    },
    'hillshade-dem': {
      type: 'raster-dem',
      tiles: [AWS_TERRARIUM_URL],
      tileSize: 256,
      maxzoom: 15,
      encoding: 'terrarium',
    },
    'overture-buildings': {
      type: 'vector',
      url: OVERTURE_BUILDINGS_PMTILES,
      attribution: '© Overture Maps Foundation (ODbL)',
    },
  };

  const layers: LayerSpecification[] = [
    {
      id: 'background',
      type: 'background',
      paint: { 'background-color': p.bg },
    },
    {
      id: 'landuse-residential',
      type: 'fill',
      source: 'openmaptiles',
      'source-layer': 'landuse',
      filter: ['in', ['get', 'class'], ['literal', ['residential', 'commercial', 'industrial']]],
      paint: {
        'fill-color': p.landuse,
        'fill-opacity': 0.52,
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
        'fill-opacity': 0.58,
      },
    },
    {
      id: 'landuse-park',
      type: 'fill',
      source: 'openmaptiles',
      'source-layer': 'park',
      paint: {
        'fill-color': p.park,
        'fill-opacity': 0.72,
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
        'line-width': 1.0,
        'line-opacity': 0.42,
      },
    },
    {
      id: 'terrain-hillshade',
      type: 'hillshade',
      source: 'hillshade-dem',
      minzoom: 5,
      maxzoom: 16,
      paint: {
        'hillshade-exaggeration': isDark ? 0.42 : 0.3,
        'hillshade-shadow-color': isDark ? '#05080f' : '#3d4c5e',
        'hillshade-highlight-color': isDark ? '#3a4a63' : '#ffffff',
        'hillshade-accent-color': isDark ? '#1a2333' : '#8b97a6',
      },
    },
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
      id: 'water-shore-glow',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'water',
      minzoom: 9,
      paint: {
        'line-color': p.waterShore,
        'line-width': ['interpolate', ['linear'], ['zoom'], 9, 3, 15, 10],
        'line-blur': ['interpolate', ['linear'], ['zoom'], 9, 2, 15, 6],
        'line-opacity': 0.24,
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
        'line-width': ['interpolate', ['linear'], ['zoom'], 10, 0.7, 16, 1.3],
        'line-opacity': 0.56,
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
    {
      id: 'boundary-admin',
      type: 'line',
      source: 'openmaptiles',
      'source-layer': 'boundary',
      filter: ['<=', ['get', 'admin_level'], 4],
      paint: {
        'line-color': p.boundary,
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
        'line-color': p.path,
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
        'line-opacity': 0.82,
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
        'line-color': p.minor,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 13, 0.9, 17, 6.8],
      },
    },
    ...(isDark
      ? ([
          {
            id: 'road-major-night-glow',
            type: 'line',
            source: 'openmaptiles',
            'source-layer': 'transportation',
            minzoom: 10,
            filter: ['in', ['get', 'class'], ['literal', ['primary', 'secondary', 'tertiary']]],
            layout: { 'line-cap': 'round', 'line-join': 'round' },
            paint: {
              'line-color': '#ffc678',
              'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 10, 4.5, 16, 22],
              'line-blur': ['interpolate', ['linear'], ['zoom'], 10, 4, 16, 10],
              'line-opacity': 0.16,
            },
          },
          {
            id: 'road-motorway-night-glow',
            type: 'line',
            source: 'openmaptiles',
            'source-layer': 'transportation',
            minzoom: 8,
            filter: ['in', ['get', 'class'], ['literal', ['motorway', 'trunk']]],
            layout: { 'line-cap': 'round', 'line-join': 'round' },
            paint: {
              'line-color': '#ffd699',
              'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 8, 5, 16, 26],
              'line-blur': ['interpolate', ['linear'], ['zoom'], 8, 5, 16, 12],
              'line-opacity': 0.14,
            },
          },
        ] as LayerSpecification[])
      : []),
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
        'line-opacity': 0.88,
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
        'line-color': p.major,
        'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 9, 0.9, 16, 10.5],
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
        'line-opacity': 0.92,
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
        'line-color': p.rail,
        'line-width': ['interpolate', ['linear'], ['zoom'], 10, 0.9, 16, 2.1],
        'line-dasharray': [4, 2],
        'line-opacity': 0.78,
      },
    },
    {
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
    },
    {
      id: 'wood-canopy-shadow',
      type: 'fill',
      source: 'openmaptiles',
      'source-layer': 'landcover',
      minzoom: 13.5,
      filter: ['in', ['get', 'class'], ['literal', ['wood', 'forest']]],
      paint: {
        'fill-color': isDark ? '#060c14' : '#1d2d24',
        'fill-translate': [
          Number((shadowVec[0] * 6.5).toFixed(2)),
          Number((shadowVec[1] * 6.5).toFixed(2)),
        ],
        'fill-translate-anchor': 'map',
        'fill-opacity': isDark ? 0.22 : 0.16,
      },
    },
    {
      id: 'wood-canopy-3d',
      type: 'fill-extrusion',
      source: 'openmaptiles',
      'source-layer': 'landcover',
      minzoom: 13.5,
      filter: ['in', ['get', 'class'], ['literal', ['wood', 'forest']]],
      paint: {
        'fill-extrusion-color': isDark ? '#254a3d' : '#96bf8c',
        'fill-extrusion-height': ['interpolate', ['linear'], ['zoom'], 13.5, 0, 14.5, 8.5],
        'fill-extrusion-base': 0,
        'fill-extrusion-opacity': isDark ? 0.62 : 0.68,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    {
      id: 'park-canopy-3d',
      type: 'fill-extrusion',
      source: 'openmaptiles',
      'source-layer': 'park',
      minzoom: 14,
      paint: {
        'fill-extrusion-color': isDark ? '#2d5748' : '#a8cfa0',
        'fill-extrusion-height': ['interpolate', ['linear'], ['zoom'], 14, 0, 15.2, 3.0],
        'fill-extrusion-base': 0,
        'fill-extrusion-opacity': isDark ? 0.28 : 0.3,
        'fill-extrusion-vertical-gradient': true,
      },
    },
    ...buildInkBuildingLayers(isDark, p.ink, shadowVec),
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
        'text-color': p.waterLabel,
        'text-halo-color': p.halo,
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
        'text-color': p.roadLabel,
        'text-halo-color': p.halo,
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
        'text-color': p.roadLabel,
        'text-halo-color': p.halo,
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
        'text-color': p.placeSub,
        'text-halo-color': p.halo,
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
        'text-color': p.placeMain,
        'text-halo-color': p.halo,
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
        'text-color': p.placeSub,
        'text-halo-color': p.halo,
        'text-halo-width': 2.2,
      },
    },
  ];

  return {
    version: 8,
    glyphs: 'https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf',
    light: computeSolarLight(isDark, lat, lon),
    sky: buildSkySpec(isDark),
    terrain: {
      source: 'terrain-dem',
      exaggeration: 1.25,
    },
    sources,
    layers,
  };
}
