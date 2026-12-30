import { PublicAuthConfig } from './account.model';

export type StationModeLabel =
  | 'Rail'
  | 'Metro'
  | 'Tram'
  | 'Bus'
  | 'Ferry'
  | 'Lift'
  | 'Flex';

export interface RegionPreset {
  label: string;
  origin: string;
  destination: string;
}

export interface RegionAerialConfig {
  url: string;
  attribution: string;
  minZoom: number;
  maxZoom: number;
  tileSize: number;
}

export interface RegionTiles3dConfig {
  url: string;
  attribution: string;
  minZoom: number;
}

export interface RegionConfig {
  id: string;
  name: string;
  countryCode: string;
  timezone: string;
  currency: string;
  bbox: [number, number, number, number];
  center: [number, number];
  defaultZoom: number;
  presets: RegionPreset[];
  aerialImagery?: RegionAerialConfig;
  tiles3d?: RegionTiles3dConfig;
}

export interface PublicAppConfig {
  regions: RegionConfig[];
  defaultCenter: [number, number];
  defaultZoom: number;
  auth?: PublicAuthConfig;
}

export interface StationLocation {
  id: number;
  name: string;
  normName: string;
  lat: number;
  lon: number;
  modesMask: number;
  modes: StationModeLabel[];
  regionId: string;
  timezone: string;
  rank: number;
}

export interface PlaceLocation {
  id: number;
  name: string;
  category: string;
  locality: string;
  region: string;
  lat: number;
  lon: number;
  importance: number;
  distanceM?: number;
}

export interface LocationSuggestion {
  station: StationLocation;
  distanceM?: number;
}

export interface SelectedPlace {
  kind: 'station' | 'place' | 'current_location';
  label: string;
  subtitle: string;
  lat: number;
  lon: number;
  stationId?: number;
  regionId?: string;
  timezone?: string;
  modes?: StationModeLabel[];
  category?: string;
}

export type GeolocationStatus =
  | 'idle'
  | 'requesting'
  | 'granted'
  | 'denied'
  | 'unavailable';

export interface GeolocationState {
  status: GeolocationStatus;
  lat?: number;
  lon?: number;
  accuracyM?: number;
  headingDeg?: number | null;
  speedMps?: number | null;
  timestampMs?: number;
  watching?: boolean;
  errorMessage?: string;
}
