export type LegMode =
  | 'walk'
  | 'high_speed_rail'
  | 'intercity_rail'
  | 'regional_rail'
  | 'suburban_rail'
  | 'tram'
  | 'bus'
  | 'ferry'
  | 'cable_car'
  | 'funicular'
  | 'shared_bike';

export interface RouteEndpoint {
  label: string;
  lat: number;
  lon: number;
  stationId?: number;
}

export interface RouteQueryRequest {
  origin: RouteEndpoint;
  destination: RouteEndpoint;
  departureTimeIso: string;
}

export interface RouteStopPoint {
  name: string;
  lat: number;
  lon: number;
  timeIso: string;
  stationId?: number;
  platform?: string;
  isTransfer?: boolean;
}

export interface TripLeg {
  id: string;
  mode: LegMode;
  modeLabel: string;
  lineShortName?: string;
  headsign?: string;
  operator?: string;
  from: RouteStopPoint;
  to: RouteStopPoint;
  intermediateStops: RouteStopPoint[];
  durationSec: number;
  distanceM: number;

  geometry: [number, number][];
  color: string;
  isDashed?: boolean;
  notes?: string;
}

export interface TransferSegment {
  afterLegId: string;
  stationName: string;
  lat: number;
  lon: number;
  durationSec: number;
  walkDistanceM: number;
  fromPlatform?: string;
  toPlatform?: string;
  isStaySeated?: boolean;
}

export interface PaymentLink {
  label: string;
  url: string;
  kind: string;
}

export interface TicketingInfo {
  authority: string;
  productName: string;
  currency: string;
  regularFare: number;
  reducedFare?: number;
  reducedLabel?: string;
  zones: string[];
  zonesSummary: string;
  travelDate: string;
  validFromIso: string;
  validUntilIso: string;
  validityLabel: string;
  isEstimate: boolean;
  paymentSteps: string[];
  links: PaymentLink[];
}

export interface Itinerary {
  id: string;
  tag: string;
  summaryTitle: string;
  departureTimeIso: string;
  arrivalTimeIso: string;
  totalDurationSec: number;
  totalWalkSec: number;
  totalWalkM: number;
  transfersCount: number;
  legs: TripLeg[];
  transfers: TransferSegment[];
  fareEstimateChf: number;
  ticketing?: TicketingInfo;
}

export interface RouteQueryResponse {
  queryId: string;
  source: 'backend';
  computedAtIso: string;
  itineraries: Itinerary[];
}

export const LEG_MODE_STYLE: Record<
  LegMode,
  { label: string; color: string; dashed?: boolean }
> = {
  walk: { label: 'Walk', color: '#475569', dashed: true },
  high_speed_rail: { label: 'ICE / TGV', color: '#b91c1c' },
  intercity_rail: { label: 'InterCity', color: '#dc0018' },
  regional_rail: { label: 'RegioExpress', color: '#1d4ed8' },
  suburban_rail: { label: 'S-Bahn', color: '#1e3a8a' },
  tram: { label: 'Tram', color: '#0284c7' },
  bus: { label: 'Bus', color: '#d97706' },
  ferry: { label: 'Ferry', color: '#0e7490' },
  cable_car: { label: 'Cable Car', color: '#15803d' },
  funicular: { label: 'Funicular', color: '#166534' },
  shared_bike: { label: 'Shared Bike', color: '#059669', dashed: false },
};
