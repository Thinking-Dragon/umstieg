import type { ExpressionSpecification, StyleSpecification } from 'maplibre-gl';

interface ToyboxPalette {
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

const LABEL_EXPR: ExpressionSpecification = [
  'coalesce',
  ['get', 'name:latin'],
  ['get', 'name_en'],
  ['get', 'name'],
];

const LIGHT_PALETTE: ToyboxPalette = {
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

const DARK_PALETTE: ToyboxPalette = {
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

export function buildUmstiegMapStyle(isDark: boolean): StyleSpecification {
  const p = isDark ? DARK_PALETTE : LIGHT_PALETTE;

  const buildingColorExpr: ExpressionSpecification = [
    'step',
    ['coalesce', ['get', 'render_height'], 10],
    p.bldgLow,
    16,
    p.bldgMid,
    38,
    p.bldgTall,
    78,
    p.bldgSky,
  ];

  const heightExpr: ExpressionSpecification = [
    'interpolate',
    ['linear'],
    ['zoom'],
    13.4,
    0,
    14.2,
    ['coalesce', ['get', 'render_height'], 10],
  ];

  const baseExpr: ExpressionSpecification = [
    'interpolate',
    ['linear'],
    ['zoom'],
    13.4,
    0,
    14.2,
    ['coalesce', ['get', 'render_min_height'], 0],
  ];

  const roofRimBaseExpr: ExpressionSpecification = [
    'interpolate',
    ['linear'],
    ['zoom'],
    13.4,
    0,
    14.2,
    ['max', 0, ['-', ['coalesce', ['get', 'render_height'], 10], 0.75]],
  ];

  const roofCapHeightExpr: ExpressionSpecification = [
    'interpolate',
    ['linear'],
    ['zoom'],
    13.4,
    0,
    14.2,
    ['+', ['coalesce', ['get', 'render_height'], 10], 0.55],
  ];

  return {
    version: 8,
    glyphs: 'https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf',
    sources: {
      openmaptiles: {
        type: 'vector',
        url: 'https://tiles.openfreemap.org/planet',
      },
    },
    light: {
      anchor: 'viewport',
      color: p.lightColor,
      intensity: p.lightIntensity,
      position: p.lightPos,
    },
    layers: [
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
        filter: [
          'in',
          ['get', 'class'],
          ['literal', ['residential', 'suburb', 'neighbourhood', 'commercial', 'industrial']],
        ],
        paint: {
          'fill-color': p.landuse,
          'fill-opacity': 0.55,
        },
      },
      {
        id: 'park',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'park',
        paint: {
          'fill-color': p.park,
          'fill-opacity': 0.94,
        },
      },
      {
        id: 'park-outline',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'park',
        minzoom: 12,
        paint: {
          'line-color': p.parkOutline,
          'line-width': 1.1,
          'line-opacity': 0.68,
        },
      },
      {
        id: 'landcover-wood',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'landcover',
        filter: ['in', ['get', 'class'], ['literal', ['wood', 'grass', 'wetland']]],
        paint: {
          'fill-color': p.wood,
          'fill-opacity': 0.84,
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
        id: 'water-outline',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'water',
        minzoom: 10,
        paint: {
          'line-color': p.waterOutline,
          'line-width': 1.25,
          'line-opacity': 0.82,
        },
      },
      {
        id: 'waterway',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'waterway',
        paint: {
          'line-color': p.waterway,
          'line-width': ['interpolate', ['linear'], ['zoom'], 8, 1, 15, 3.2],
        },
      },
      {
        id: 'road-path',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'transportation',
        minzoom: 14,
        filter: ['in', ['get', 'class'], ['literal', ['path', 'track', 'pedestrian', 'footway']]],
        layout: { 'line-cap': 'round', 'line-join': 'round' },
        paint: {
          'line-color': p.path,
          'line-width': ['interpolate', ['linear'], ['zoom'], 14, 1, 18, 2.8],
          'line-dasharray': [2, 2],
        },
      },
      {
        id: 'road-minor-casing',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'transportation',
        minzoom: 12.5,
        filter: ['in', ['get', 'class'], ['literal', ['minor', 'service', 'street']]],
        layout: { 'line-cap': 'round', 'line-join': 'round' },
        paint: {
          'line-color': p.roadCasing,
          'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 12.5, 1.8, 18, 13],
        },
      },
      {
        id: 'road-major-casing',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'transportation',
        minzoom: 9,
        filter: [
          'in',
          ['get', 'class'],
          ['literal', ['tertiary', 'secondary', 'primary', 'trunk', 'motorway']],
        ],
        layout: { 'line-cap': 'round', 'line-join': 'round' },
        paint: {
          'line-color': p.roadCasing,
          'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 9, 1.8, 18, 19.5],
        },
      },
      {
        id: 'road-minor',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'transportation',
        minzoom: 12.5,
        filter: ['in', ['get', 'class'], ['literal', ['minor', 'service', 'street']]],
        layout: { 'line-cap': 'round', 'line-join': 'round' },
        paint: {
          'line-color': p.minor,
          'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 12.5, 1, 18, 10.5],
        },
      },
      {
        id: 'road-major',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'transportation',
        minzoom: 9,
        filter: ['in', ['get', 'class'], ['literal', ['tertiary', 'secondary', 'primary', 'trunk']]],
        layout: { 'line-cap': 'round', 'line-join': 'round' },
        paint: {
          'line-color': p.major,
          'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 9, 1.1, 18, 15.5],
        },
      },
      {
        id: 'road-motorway',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'transportation',
        minzoom: 6,
        filter: ['==', ['get', 'class'], 'motorway'],
        layout: { 'line-cap': 'round', 'line-join': 'round' },
        paint: {
          'line-color': p.motorway,
          'line-width': ['interpolate', ['exponential', 1.5], ['zoom'], 6, 0.9, 18, 17],
        },
      },
      {
        id: 'rail-base',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'transportation',
        minzoom: 11,
        filter: ['==', ['get', 'class'], 'rail'],
        paint: {
          'line-color': p.rail,
          'line-width': ['interpolate', ['linear'], ['zoom'], 11, 0.9, 16, 1.9],
          'line-dasharray': [4, 3],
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
          'line-width': ['interpolate', ['linear'], ['zoom'], 3, 0.8, 10, 1.3],
          'line-dasharray': [4, 2],
          'line-opacity': 0.5,
        },
      },
      {
        id: 'building-shadow',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 13.4,
        paint: {
          'fill-color': p.shadow,
          'fill-translate': [6, 6],
          'fill-translate-anchor': 'viewport',
        },
      },
      {
        id: 'building-2d',
        type: 'fill',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 12.5,
        paint: {
          'fill-color': p.buildingFlat,
          'fill-opacity': ['interpolate', ['linear'], ['zoom'], 12.5, 0, 13.8, 0.94],
        },
      },
      {
        id: 'building-ink-base',
        type: 'line',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 13.4,
        paint: {
          'line-color': p.ink,
          'line-width': ['interpolate', ['linear'], ['zoom'], 13.4, 0.7, 16.5, 1.15],
          'line-opacity': 0.72,
        },
      },
      {
        id: 'building-3d-walls',
        type: 'fill-extrusion',
        source: 'openmaptiles',
        'source-layer': 'building',
        minzoom: 13.4,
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
    ],
  };
}
