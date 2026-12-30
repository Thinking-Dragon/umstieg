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
  | 'shared_bike'
  | 'flight'
  | 'airport_process';

export type FlightModePreference = 'auto' | 'off' | 'prefer';

export interface UserFlightSpec {
  departureIata: string;
  arrivalIata: string;
  flightNumber?: string;
  airlineName?: string;
  departureTimeIso: string;
  arrivalTimeIso?: string;
  departureTerminal?: string;
  departureGate?: string;
  arrivalTerminal?: string;
  arrivalGate?: string;
}

export interface FlightQueryOptions {
  mode: FlightModePreference;
  hasCheckedBag?: boolean;
  trustedTraveler?: boolean;
  userFlight?: UserFlightSpec;
}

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
  flightOptions?: FlightQueryOptions;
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

export interface AirportLiveAlert {
  iata: string;
  kind: string;
  summary: string;
  avgDelayMin?: number;
  source: string;
}

export interface AirportWeatherSummary {
  icao: string;
  tempC?: number;
  windKt?: number;
  flightCategory?: string;
  weatherText?: string;
  observedAtIso?: string;
  source: string;
}

export interface FlightLegMeta {
  departureIata: string;
  arrivalIata: string;
  departureAirportName: string;
  arrivalAirportName: string;
  flightNumber?: string;
  carrierName?: string;
  codeshares?: string[];
  departureTerminal?: string;
  departureGate?: string;
  departureGateCoord?: [number, number];
  arrivalTerminal?: string;
  arrivalGate?: string;
  arrivalGateCoord?: [number, number];
  baggageCarousel?: string;
  status: string;
  scheduleKind: string;
  gateConfidence: string;
  dataSource: string;
  isInternational: boolean;
  usPreclearance: boolean;
  departureBufferMin: number;
  arrivalBufferMin: number;
  co2KgEstimate?: number;
  departureFidsUrl: string;
  arrivalFidsUrl: string;
  alerts?: AirportLiveAlert[];
  departureWeather?: AirportWeatherSummary;
  arrivalWeather?: AirportWeatherSummary;
  liveUpdatedAtIso?: string;
}

export interface ConnectorStatusInfo {
  id: string;
  name: string;
  enabled: boolean;
  license: string;
  capabilities: string[];
}

export interface PublicAirportInfo {
  iata: string;
  icao: string;
  name: string;
  city: string;
  countryCode: string;
  timezone: string;
  regionId: string;
  lat: number;
  lon: number;
  usPreclearance: boolean;
  fidsUrl: string;
  osmGateCount: number;
  sampleGates: string[];
  alerts: AirportLiveAlert[];
  weather?: AirportWeatherSummary;
}

export interface PublicAirportsResponse {
  updatedAtIso?: string;
  connectors: ConnectorStatusInfo[];
  airports: PublicAirportInfo[];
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
  flightMeta?: FlightLegMeta;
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
  zoneTones?: string[];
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
  fareEstimate: number;
  fareCurrency?: string;
  ticketing?: TicketingInfo;
  ticketingSegments?: TicketingInfo[];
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
  high_speed_rail: { label: 'High-Speed Rail', color: '#b91c1c' },
  intercity_rail: { label: 'InterCity Rail', color: '#dc0018' },
  regional_rail: { label: 'Regional Rail', color: '#1d4ed8' },
  suburban_rail: { label: 'Suburban Rail', color: '#1e3a8a' },
  tram: { label: 'Tram / Light Rail', color: '#0284c7' },
  bus: { label: 'Bus', color: '#d97706' },
  ferry: { label: 'Ferry', color: '#0e7490' },
  cable_car: { label: 'Cable Car', color: '#15803d' },
  funicular: { label: 'Funicular', color: '#166534' },
  shared_bike: { label: 'Shared Bike', color: '#059669', dashed: false },
  flight: { label: 'Flight', color: '#0284c7', dashed: false },
  airport_process: { label: 'Airport', color: '#0f766e', dashed: true },
};
