import { Itinerary, RouteEndpoint } from './routing.model';

export type AuthMode = 'disabled' | 'optional' | 'required';

export interface PublicAuthProvider {
  id: string;
  label: string;
  startUrl: string;
}

export interface PublicAuthConfig {
  mode: AuthMode;
  databaseReady: boolean;
  localEnabled: boolean;
  localAllowSignup: boolean;
  providers: PublicAuthProvider[];
  webPushPublicKey?: string;
}

export interface LinkedIdentity {
  provider: string;
  providerEmail?: string;
  linkedAtIso: string;
}

export interface UserProfile {
  id: string;
  email: string;
  emailVerified: boolean;
  displayName: string;
  avatarUrl?: string;
  hasPassword: boolean;
  identities: LinkedIdentity[];
  preferences: Record<string, unknown>;
  createdAtIso: string;
}

export interface AuthTokenResponse {
  accessToken: string;
  expiresInSec: number;
  refreshToken?: string;
  user: UserProfile;
}

export interface SavedFlightLegRecord {
  id?: string;
  legOrder: number;
  carrierIata: string;
  flightNumber: string;
  depIata: string;
  arrIata: string;
  schedDepUtc: string;
  schedArrUtc: string;
  terminal: string;
  gate: string;
  bookingRef: string;
}

export interface LiveCheckBadge {
  label: string;
  status: 'ok' | 'warning' | 'alert' | string;
  detail: string;
}

export interface LiveTripRecheckResult {
  checkedAtIso: string;
  overallStatus: 'ok' | 'warning' | 'alert' | string;
  headline: string;
  delayMinutes: number;
  checks: LiveCheckBadge[];
  suggestedItinerary?: Itinerary;
}

export interface SavedTripRecord {
  id: string;
  title: string;
  status: 'scheduled' | 'active' | 'completed' | 'archived' | string;
  originPoint: RouteEndpoint;
  destinationPoint: RouteEndpoint;
  plannedDepartureIso: string;
  plannedArrivalIso: string;
  originTimezone: string;
  itinerarySnapshot: Itinerary;
  liveStatusCache?: LiveTripRecheckResult;
  alertLeadMinutes: number[];
  notes: string;
  offlinePinned: boolean;
  flights: SavedFlightLegRecord[];
  nextAlertIso?: string;
  createdAtIso: string;
  updatedAtIso: string;
}

export interface CreateSavedTripRequest {
  title?: string;
  originPoint: RouteEndpoint;
  destinationPoint: RouteEndpoint;
  originTimezone?: string;
  itinerary: Itinerary;
  alertLeadMinutes?: number[];
  notes?: string;
  flights?: SavedFlightLegRecord[];
}

export interface UpdateSavedTripRequest {
  title?: string;
  status?: string;
  itinerary?: Itinerary;
  alertLeadMinutes?: number[];
  notes?: string;
  offlinePinned?: boolean;
  flights?: SavedFlightLegRecord[];
}

export interface NotificationEndpointRequest {
  channel: 'web_push' | 'fcm' | 'unified_push' | string;
  endpointToken: string;
  webPushKeys?: Record<string, unknown>;
  deviceLabel?: string;
}

export interface NotificationEndpointInfo {
  id: string;
  channel: string;
  deviceLabel: string;
  enabled: boolean;
  lastSeenIso: string;
}

export interface DueNotificationItem {
  id: string;
  savedTripId: string;
  kind: string;
  leadMinutes: number;
  fireAtIso: string;
  status: string;
  payload: Record<string, unknown>;
}

export interface FlightLookupRequest {
  flightNumber: string;
  date?: string;
  departureIata?: string;
  arrivalIata?: string;
}

export interface FlightLookupResponse {
  foundLive: boolean;
  flightNumber: string;
  carrierIata: string;
  airlineName: string;
  departureIata?: string;
  arrivalIata?: string;
  departureTimeIso?: string;
  arrivalTimeIso?: string;
  estimatedDurationMin?: number;
  departureTerminal?: string;
  departureGate?: string;
  arrivalTerminal?: string;
  arrivalGate?: string;
  status: string;
  dataSource: string;
}

export interface BookedFlightLegInput {
  flightNumber?: string;
  departureIata: string;
  arrivalIata: string;
  departureTimeIso: string;
  arrivalTimeIso?: string;
  departureTerminal?: string;
  departureGate?: string;
  arrivalTerminal?: string;
  arrivalGate?: string;
  bookingRef?: string;
}

export interface MultiLegFlightRouteRequest {
  origin: RouteEndpoint;
  destination: RouteEndpoint;
  flights: BookedFlightLegInput[];
  hasCheckedBag?: boolean;
  trustedTraveler?: boolean;
}

export interface LayoverValidation {
  afterLegIndex: number;
  fromIata: string;
  toIata: string;
  layoverMin: number;
  mctMin: number;
  status: 'ok' | 'tight' | 'invalid' | 'inter_airport' | string;
  message: string;
}

export interface MultiLegFlightRouteResponse {
  queryId: string;
  computedAtIso: string;
  layovers: LayoverValidation[];
  itineraries: Itinerary[];
}
