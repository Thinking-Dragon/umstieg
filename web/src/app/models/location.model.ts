export type StationModeLabel =
  | 'Rail'
  | 'Metro'
  | 'Tram'
  | 'Bus'
  | 'Ferry'
  | 'Lift'
  | 'Flex';

export interface StationLocation {
  id: number;
  name: string;
  normName: string;
  lat: number;
  lon: number;
  modesMask: number;
  modes: StationModeLabel[];
  inCh: boolean;
  didok: string;
  rank: number;
}

export interface LocationSuggestion {
  station: StationLocation;
  distanceM?: number;
}

export interface SelectedPlace {
  kind: 'station' | 'current_location';
  label: string;
  subtitle: string;
  lat: number;
  lon: number;
  stationId?: number;
  didok?: string;
  modes?: StationModeLabel[];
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
  errorMessage?: string;
}
