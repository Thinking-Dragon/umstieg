import {
  Component,
  OnDestroy,
  OnInit,
  computed,
  effect,
  inject,
  signal,
  untracked,
} from '@angular/core';
import { Subscription, forkJoin } from 'rxjs';
import {
  SbbMiniButton,
  SbbTransparentButton,
} from '@sbb-esta/lyne-angular/button';
import { SbbChipLabel } from '@sbb-esta/lyne-angular/chip-label';
import { SbbClock } from '@sbb-esta/lyne-angular/clock';
import { SbbDivider } from '@sbb-esta/lyne-angular/divider';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { SbbLoadingIndicator } from '@sbb-esta/lyne-angular/loading-indicator';
import { SbbNotification } from '@sbb-esta/lyne-angular/notification';
import {
  SbbPearlChain,
  SbbPearlChainNode,
} from '@sbb-esta/lyne-angular/pearl-chain';
import { AccountPanelComponent } from './components/account-panel/account-panel';
import { AuthModalComponent } from './components/auth-modal/auth-modal';
import {
  FlightBuilderPanelComponent,
  FlightProposalSelection,
} from './components/flight-builder-panel/flight-builder-panel';
import { GoNavigationPanelComponent } from './components/go-navigation-panel/go-navigation-panel';
import { LocationAutocompleteComponent } from './components/location-autocomplete/location-autocomplete';
import { SavedTripsPanelComponent } from './components/saved-trips-panel/saved-trips-panel';
import { TripMapComponent } from './components/trip-map/trip-map';
import {
  GatePinRequest,
  TripSummaryPanelComponent,
} from './components/trip-summary-panel/trip-summary-panel';
import { SavedFlightLegRecord, SavedTripRecord } from './models/account.model';
import { RegionPreset, SelectedPlace } from './models/location.model';
import {
  FlightModePreference,
  FlightQueryOptions,
  Itinerary,
  LegMode,
  PublicAirportInfo,
  RouteQueryResponse,
  UserFlightSpec,
} from './models/routing.model';
import { AuthService } from './services/auth.service';
import { GeolocationService } from './services/geolocation.service';
import { GoNavigationService } from './services/go-navigation.service';
import { LocationIndexService } from './services/location-index.service';
import { PlatformService } from './services/platform.service';
import { RoutingService } from './services/routing.service';
import { SavedTripsService } from './services/saved-trips.service';

interface PearlNodeSpec {
  key: string;
  type: 'start' | 'stop' | 'end';
  walk: 'arrival' | 'departure' | null;
  arrival: string | null;
  departure: string | null;
}

function currentLocalDateInput(): string {
  const now = new Date();
  const y = String(now.getFullYear());
  const mo = String(now.getMonth() + 1).padStart(2, '0');
  const da = String(now.getDate()).padStart(2, '0');
  return `${y}-${mo}-${da}`;
}

function currentLocalTimeInput(): string {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

function formatZoneOffset(date: Date, timeZone: string): string | null {
  try {
    const parts = new Intl.DateTimeFormat('en-US', {
      timeZone,
      timeZoneName: 'shortOffset',
    }).formatToParts(date);
    const raw = parts.find((p) => p.type === 'timeZoneName')?.value ?? '';
    if (raw === 'GMT' || raw === 'UTC') {
      return '+00:00';
    }
    const m = /^(?:GMT|UTC)([+-])(\d{1,2})(?::?(\d{2}))?$/.exec(raw);
    if (!m) return null;
    return `${m[1]}${m[2].padStart(2, '0')}:${(m[3] ?? '00').padStart(2, '0')}`;
  } catch {
    return null;
  }
}

function dateTimeInputToIso(
  ymd: string,
  hhmm: string,
  timeZone?: string,
): string {
  const dateMatch = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  const now = new Date();
  const y = dateMatch ? dateMatch[1] : String(now.getFullYear());
  const mo = dateMatch ? dateMatch[2] : String(now.getMonth() + 1).padStart(2, '0');
  const da = dateMatch ? dateMatch[3] : String(now.getDate()).padStart(2, '0');
  const [hStr, mStr] = hhmm.split(':');
  const h = Number(hStr);
  const m = Number(mStr);
  const hh = Number.isNaN(h) ? '08' : String(h).padStart(2, '0');
  const mm = Number.isNaN(m) ? '30' : String(m).padStart(2, '0');

  if (timeZone) {
    const refDate = new Date(Number(y), Number(mo) - 1, Number(da), 12, 0, 0);
    const offset = formatZoneOffset(refDate, timeZone);
    if (offset) {
      return `${y}-${mo}-${da}T${hh}:${mm}:00${offset}`;
    }
  }
  return `${y}-${mo}-${da}T${hh}:${mm}:00`;
}

function formatReadableDate(ymd: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  if (!m) return ymd;
  const dt = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  if (Number.isNaN(dt.getTime())) return ymd;
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const diffDays = Math.round((dt.getTime() - today.getTime()) / 86400000);
  const formatted = dt.toLocaleDateString(undefined, {
    weekday: 'short',
    month: 'short',
    day: 'numeric',
  });
  if (diffDays === 0) return `Today · ${formatted}`;
  if (diffDays === 1) return `Tomorrow · ${formatted}`;
  return formatted;
}

@Component({
  selector: 'app-root',
  standalone: true,
  imports: [
    AccountPanelComponent,
    AuthModalComponent,
    FlightBuilderPanelComponent,
    GoNavigationPanelComponent,
    LocationAutocompleteComponent,
    SavedTripsPanelComponent,
    TripMapComponent,
    TripSummaryPanelComponent,
    SbbClock,
    SbbMiniButton,
    SbbTransparentButton,
    SbbChipLabel,
    SbbIcon,
    SbbDivider,
    SbbNotification,
    SbbLoadingIndicator,
    SbbPearlChain,
    SbbPearlChainNode,
  ],
  templateUrl: './app.html',
  styleUrl: './app.css',
})
export class App implements OnInit, OnDestroy {
  readonly auth = inject(AuthService);
  readonly savedTrips = inject(SavedTripsService);
  readonly platform = inject(PlatformService);
  private readonly geo = inject(GeolocationService);
  private readonly goNav = inject(GoNavigationService);
  private readonly locationIndex = inject(LocationIndexService);
  private readonly routing = inject(RoutingService);

  readonly geoState = this.geo.state;
  readonly goSnapshot = this.goNav.snapshot;
  readonly goFollowUser = this.goNav.followUser;
  readonly goAudioEnabled = this.goNav.audioEnabled;
  readonly configLoaded = this.locationIndex.loaded;
  readonly presets = this.locationIndex.presets;
  readonly defaultMapCenter = computed<[number, number]>(
    () => this.locationIndex.appConfig().defaultCenter,
  );
  readonly defaultMapZoom = computed<number>(
    () => this.locationIndex.appConfig().defaultZoom,
  );

  readonly activeSection = signal<'explore' | 'trips' | 'flights' | 'account'>('explore');
  readonly readyTripId = signal<string | null>(null);
  readonly saveToast = signal<string | null>(null);

  readonly origin = signal<SelectedPlace | null>(null);
  readonly destination = signal<SelectedPlace | null>(null);
  readonly departureDate = signal<string>(currentLocalDateInput());
  readonly departureTime = signal<string>(currentLocalTimeInput());
  readonly departureDateLabel = computed(() =>
    formatReadableDate(this.departureDate()),
  );

  readonly isRouting = signal<boolean>(false);
  readonly routingError = signal<string | null>(null);
  readonly routeResponse = signal<RouteQueryResponse | null>(null);
  readonly selectedItineraryId = signal<string | null>(null);
  readonly focusedLegId = signal<string | null>(null);
  readonly panelView = signal<'planner' | 'details' | 'go'>('planner');
  readonly panelCollapsed = signal<boolean>(false);
  readonly isMobilePortrait = signal<boolean>(false);
  readonly sheetTall = signal<boolean>(false);

  readonly flightMode = signal<FlightModePreference>('auto');
  readonly hasCheckedBag = signal<boolean>(false);
  readonly trustedTraveler = signal<boolean>(false);
  readonly flightDrawerOpen = signal<boolean>(false);
  readonly airportsCatalog = signal<PublicAirportInfo[]>([]);
  readonly userFlight = signal<UserFlightSpec | null>(null);
  readonly draftDepIata = signal<string>('YUL');
  readonly draftArrIata = signal<string>('YVR');
  readonly draftFlightNumber = signal<string>('');
  readonly draftFlightTime = signal<string>('12:00');
  readonly draftDepGate = signal<string>('');

  private userModifiedOrigin = false;
  private autoResumeGo = false;
  private suppressAutoRoute = false;
  private pendingGpsTarget: 'origin' | 'destination' | null = null;
  private toastTimer: ReturnType<typeof setTimeout> | null = null;
  private routeSub: Subscription | null = null;
  private nearestSub: Subscription | null = null;
  private presetSub: Subscription | null = null;
  private airportsSub: Subscription | null = null;
  private mobileMq: MediaQueryList | null = null;
  private readonly onMobileMqChange = (e: MediaQueryListEvent): void => {
    this.isMobilePortrait.set(e.matches);
    if (!e.matches) {
      this.sheetTall.set(false);
    }
  };
  private readonly onWindowOpenUrl = (ev: Event): void => {
    const detail = (ev as CustomEvent<string>).detail;
    if (typeof detail === 'string') {
      this.handleOpenUrl(detail);
    }
  };
  private readonly onSwMessage = (ev: MessageEvent): void => {
    const data = ev.data as { type?: string; url?: string } | undefined;
    if (data?.type === 'UMSTIEG_OPEN_URL' && data.url) {
      this.handleOpenUrl(data.url);
    }
  };

  readonly isGoMode = computed(
    () => this.panelView() === 'go' && this.goNav.isActive(),
  );

  readonly itineraries = computed<Itinerary[]>(
    () => this.routeResponse()?.itineraries ?? [],
  );

  readonly selectedItinerary = computed<Itinerary | null>(() => {
    const id = this.selectedItineraryId();
    if (!id) return null;
    return this.itineraries().find((it) => it.id === id) ?? null;
  });

  readonly canSwap = computed(
    () => this.origin() !== null || this.destination() !== null,
  );

  readonly selectedDraftDepAirport = computed<PublicAirportInfo | null>(() => {
    const code = this.draftDepIata();
    return this.airportsCatalog().find((a) => a.iata === code) ?? null;
  });

  readonly userInitials = computed<string>(() => {
    const u = this.auth.user();
    if (!u) return '';
    return (u.displayName || u.email || 'U')
      .split(/\s+/)
      .slice(0, 2)
      .map((p) => p[0]?.toUpperCase() || '')
      .join('');
  });

  constructor() {
    effect(() => {
      const g = this.geoState();
      if (untracked(() => this.goNav.isActive())) {
        return;
      }
      if (g.status !== 'granted' || g.lat === undefined || g.lon === undefined) {
        return;
      }

      const lat = g.lat;
      const lon = g.lon;
      const target = this.pendingGpsTarget;
      const curOrig = untracked(() => this.origin());
      const shouldUpdateOrigin =
        target === 'origin' ||
        (!target &&
          !this.userModifiedOrigin &&
          (curOrig === null || curOrig.kind === 'current_location'));
      const shouldUpdateDest = target === 'destination';
      if (!shouldUpdateOrigin && !shouldUpdateDest) {
        return;
      }
      if (
        shouldUpdateOrigin &&
        curOrig &&
        curOrig.kind === 'current_location' &&
        Math.abs(curOrig.lat - lat) < 1e-5 &&
        Math.abs(curOrig.lon - lon) < 1e-5
      ) {
        this.pendingGpsTarget = null;
        return;
      }

      this.pendingGpsTarget = null;
      this.nearestSub?.unsubscribe();
      this.nearestSub = this.locationIndex
        .findNearestStation(lat, lon)
        .subscribe((nearest) => {
          const regionTz =
            nearest?.station.timezone ||
            this.locationIndex.regionForCoords(lat, lon)?.timezone;
          const currentPlace: SelectedPlace = {
            kind: 'current_location',
            label: 'Current Location',
            subtitle: nearest
              ? `Near ${nearest.station.name} (${
                  (nearest.distanceM ?? 0) < 1000
                    ? `${nearest.distanceM ?? 0} m`
                    : `${((nearest.distanceM ?? 0) / 1000).toFixed(1)} km`
                })`
              : `${lat.toFixed(4)}, ${lon.toFixed(4)}`,
            lat,
            lon,
            timezone: regionTz,
          };
          if (shouldUpdateDest) {
            this.destination.set(currentPlace);
          } else {
            this.origin.set(currentPlace);
          }
        });
    });

    effect(() => {
      const orig = this.origin();
      const dest = this.destination();
      const depDate = this.departureDate();
      const depTime = this.departureTime();
      const fMode = this.flightMode();
      const checkedBag = this.hasCheckedBag();
      const trusted = this.trustedTraveler();
      const uf = this.userFlight();

      if (this.suppressAutoRoute) {
        this.suppressAutoRoute = false;
        return;
      }

      this.routeSub?.unsubscribe();
      this.routeSub = null;

      if (!orig || !dest) {
        untracked(() => this.goNav.stop());
        this.autoResumeGo = false;
        this.isRouting.set(false);
        this.routingError.set(null);
        this.routeResponse.set(null);
        this.selectedItineraryId.set(null);
        this.focusedLegId.set(null);
        this.panelView.set('planner');
        return;
      }

      const resumeGo = this.autoResumeGo;
      if (!resumeGo) {
        untracked(() => this.goNav.stop());
      }

      this.isRouting.set(true);
      this.routingError.set(null);
      const keepDetails = untracked(() => this.panelView()) === 'details' && uf !== null;
      if (!keepDetails) {
        this.selectedItineraryId.set(null);
        this.focusedLegId.set(null);
      }
      if (!resumeGo && !keepDetails) {
        this.panelView.set('planner');
      }

      const originTz =
        orig.timezone ||
        untracked(() =>
          this.locationIndex.regionForCoords(orig.lat, orig.lon)?.timezone,
        );

      const flightOptions: FlightQueryOptions = {
        mode: fMode,
        hasCheckedBag: checkedBag,
        trustedTraveler: trusted,
        userFlight: uf ?? undefined,
      };

      this.routeSub = this.routing
        .queryRoutes({
          origin: {
            label: orig.label,
            lat: orig.lat,
            lon: orig.lon,
            stationId: orig.stationId,
          },
          destination: {
            label: dest.label,
            lat: dest.lat,
            lon: dest.lon,
            stationId: dest.stationId,
          },
          departureTimeIso: dateTimeInputToIso(depDate, depTime, originTz),
          flightOptions,
        })
        .subscribe({
          next: (res) => {
            this.routeResponse.set(res);
            this.isRouting.set(false);
            if (keepDetails && res.itineraries.length > 0) {
              this.selectedItineraryId.set(res.itineraries[0].id);
            }
            if (this.autoResumeGo) {
              this.autoResumeGo = false;
              const best = res.itineraries[0];
              if (best) {
                this.selectedItineraryId.set(best.id);
                this.panelView.set('go');
                this.goNav.start(best);
              } else {
                this.goNav.stop();
                this.panelView.set('planner');
              }
            }
          },
          error: (err) => {
            console.error('Route query failed:', err);
            this.autoResumeGo = false;
            this.goNav.stop();
            this.panelView.set('planner');
            this.routeResponse.set(null);
            this.routingError.set(
              'Unable to retrieve routes from the routing backend.',
            );
            this.isRouting.set(false);
          },
        });
    });

    effect(() => {
      const authed = this.auth.isAuthenticated();
      if (authed) {
        untracked(() => {
          void this.savedTrips.loadTrips();
          void this.savedTrips.loadNotificationEndpoints();
        });
      }
    });
  }

  ngOnInit(): void {
    if (typeof window !== 'undefined' && 'matchMedia' in window) {
      this.mobileMq = window.matchMedia('(max-width: 639px) and (min-height: 501px)');
      this.isMobilePortrait.set(this.mobileMq.matches);
      this.mobileMq.addEventListener('change', this.onMobileMqChange);
      window.addEventListener('umstieg:open-url', this.onWindowOpenUrl);
      if ('serviceWorker' in navigator) {
        navigator.serviceWorker.addEventListener('message', this.onSwMessage);
      }
    }

    this.platform.registerDeepLinkHandler((url) => this.handleOpenUrl(url));

    void this.auth.initialize().then(async () => {
      if (this.auth.isAuthenticated()) {
        await this.savedTrips.loadTrips();
        await this.savedTrips.loadNotificationEndpoints();
      } else {
        await this.savedTrips.hydrateOfflineVault();
      }
      if (typeof window !== 'undefined') {
        this.handleOpenUrl(window.location.pathname);
      }
    });

    this.airportsSub = this.routing.getFlightAirports().subscribe({
      next: (res) => {
        this.airportsCatalog.set(res.airports);
      },
      error: () => {},
    });

    this.geo.requestCurrentLocation();
  }

  ngOnDestroy(): void {
    this.goNav.stop();
    this.savedTrips.stopNotificationPolling();
    if (this.toastTimer) clearTimeout(this.toastTimer);
    this.routeSub?.unsubscribe();
    this.nearestSub?.unsubscribe();
    this.presetSub?.unsubscribe();
    this.airportsSub?.unsubscribe();
    this.mobileMq?.removeEventListener('change', this.onMobileMqChange);
    if (typeof window !== 'undefined') {
      window.removeEventListener('umstieg:open-url', this.onWindowOpenUrl);
      if ('serviceWorker' in navigator) {
        navigator.serviceWorker.removeEventListener('message', this.onSwMessage);
      }
    }
  }

  setSection(section: 'explore' | 'trips' | 'flights' | 'account'): void {
    this.activeSection.set(section);
    this.panelCollapsed.set(false);
    if (section !== 'explore') {
      this.panelView.set('planner');
    }
    if (section === 'trips' && this.auth.isAuthenticated()) {
      void this.savedTrips.loadTrips();
    }
  }

  onAuthenticated(): void {
    void this.savedTrips.loadTrips();
    void this.savedTrips.loadNotificationEndpoints();
  }

  saveCurrentItinerary(): void {
    const trip = this.selectedItinerary();
    const orig = this.origin();
    const dest = this.destination();
    if (!trip || !orig || !dest) {
      return;
    }
    this.saveItineraryWithAuth(trip, orig, dest);
  }

  saveExploreTrip(trip: Itinerary, ev: Event): void {
    ev.stopPropagation();
    const orig = this.origin();
    const dest = this.destination();
    if (!orig || !dest) {
      return;
    }
    this.saveItineraryWithAuth(trip, orig, dest);
  }

  private saveItineraryWithAuth(
    trip: Itinerary,
    orig: SelectedPlace,
    dest: SelectedPlace,
    flights?: SavedFlightLegRecord[],
  ): void {
    this.auth.requireAuth(
      'Sign in to save this trip and receive travel-day departure alerts.',
      () => {
        void this.savedTrips
          .saveTrip({
            title: `${orig.label} → ${dest.label}`,
            originPoint: {
              label: orig.label,
              lat: orig.lat,
              lon: orig.lon,
              stationId: orig.stationId,
            },
            destinationPoint: {
              label: dest.label,
              lat: dest.lat,
              lon: dest.lon,
              stationId: dest.stationId,
            },
            originTimezone:
              orig.timezone ||
              this.locationIndex.regionForCoords(orig.lat, orig.lon)?.timezone ||
              'UTC',
            itinerary: trip,
            flights,
          })
          .then((saved) => {
            if (saved) {
              this.showSaveToast(`Saved "${saved.title}" to My Trips`);
            }
          });
      },
    );
  }

  onFlightProposalsGenerated(sel: FlightProposalSelection): void {
    this.hydrateExternalItineraries(sel.origin, sel.destination, sel.itineraries, sel.selected);
  }

  onFlightProposalPreviewed(sel: FlightProposalSelection): void {
    this.hydrateExternalItineraries(sel.origin, sel.destination, sel.itineraries, sel.selected);
    this.activeSection.set('explore');
    this.panelView.set('details');
  }

  onFlightProposalSave(sel: FlightProposalSelection): void {
    this.hydrateExternalItineraries(sel.origin, sel.destination, sel.itineraries, sel.selected);
    this.saveItineraryWithAuth(sel.selected, sel.origin, sel.destination, sel.flights);
  }

  onOpenSavedTripDetails(trip: SavedTripRecord): void {
    const orig: SelectedPlace = {
      kind: trip.originPoint.stationId ? 'station' : 'place',
      label: trip.originPoint.label,
      subtitle: 'Saved origin',
      lat: trip.originPoint.lat,
      lon: trip.originPoint.lon,
      stationId: trip.originPoint.stationId,
      timezone: trip.originTimezone,
    };
    const dest: SelectedPlace = {
      kind: trip.destinationPoint.stationId ? 'station' : 'place',
      label: trip.destinationPoint.label,
      subtitle: 'Saved destination',
      lat: trip.destinationPoint.lat,
      lon: trip.destinationPoint.lon,
      stationId: trip.destinationPoint.stationId,
    };
    this.hydrateExternalItineraries(orig, dest, [trip.itinerarySnapshot], trip.itinerarySnapshot);
    this.activeSection.set('explore');
    this.panelView.set('details');
  }

  onStartSavedTripGo(trip: SavedTripRecord): void {
    this.readyTripId.set(null);
    this.savedTrips.dismissBanner();
    this.onOpenSavedTripDetails(trip);
    this.startGoMode();
  }

  openAlertTrip(tripId: string): void {
    this.savedTrips.dismissBanner();
    this.activeSection.set('trips');
    this.panelView.set('planner');
    this.panelCollapsed.set(false);
    this.readyTripId.set(tripId);
    void this.savedTrips.recheckTrip(tripId);
  }

  private hydrateExternalItineraries(
    orig: SelectedPlace,
    dest: SelectedPlace,
    itineraries: Itinerary[],
    selected: Itinerary,
  ): void {
    this.suppressAutoRoute = true;
    this.userModifiedOrigin = true;
    this.origin.set(orig);
    this.destination.set(dest);
    this.routeResponse.set({
      queryId: `ext-${Date.now()}`,
      source: 'backend',
      computedAtIso: new Date().toISOString(),
      itineraries,
    });
    this.selectedItineraryId.set(selected.id);
    this.focusedLegId.set(null);
  }

  private handleOpenUrl(rawUrl: string): void {
    const match = /\/go\/([0-9a-fA-F-]{36})/.exec(rawUrl);
    if (match) {
      this.openAlertTrip(match[1]);
    }
  }

  private showSaveToast(msg: string): void {
    this.saveToast.set(msg);
    if (this.toastTimer) clearTimeout(this.toastTimer);
    this.toastTimer = setTimeout(() => this.saveToast.set(null), 4000);
  }

  onOriginSelected(place: SelectedPlace): void {
    this.userModifiedOrigin = true;
    this.origin.set(place);
  }

  onOriginCleared(): void {
    this.userModifiedOrigin = true;
    this.origin.set(null);
  }

  onDestinationSelected(place: SelectedPlace): void {
    this.destination.set(place);
  }

  onDestinationCleared(): void {
    this.destination.set(null);
  }

  onUseCurrentLocation(target: 'origin' | 'destination'): void {
    const g = this.geoState();
    if (g.status === 'granted' && g.lat !== undefined && g.lon !== undefined) {
      const lat = g.lat;
      const lon = g.lon;
      this.nearestSub?.unsubscribe();
      this.nearestSub = this.locationIndex
        .findNearestStation(lat, lon)
        .subscribe((nearest) => {
          const regionTz =
            nearest?.station.timezone ||
            this.locationIndex.regionForCoords(lat, lon)?.timezone;
          const place: SelectedPlace = {
            kind: 'current_location',
            label: 'Current Location',
            subtitle: nearest
              ? `Near ${nearest.station.name}`
              : `${lat.toFixed(4)}, ${lon.toFixed(4)}`,
            lat,
            lon,
            timezone: regionTz,
          };
          if (target === 'origin') {
            this.userModifiedOrigin = false;
            this.origin.set(place);
          } else {
            this.destination.set(place);
          }
        });
    } else {
      this.pendingGpsTarget = target;
      if (target === 'origin') this.userModifiedOrigin = false;
      this.geo.requestCurrentLocation();
    }
  }

  retryGeolocation(): void {
    if (this.isGoMode()) {
      this.geo.startWatching();
      return;
    }
    this.pendingGpsTarget = 'origin';
    this.userModifiedOrigin = false;
    this.geo.requestCurrentLocation();
  }

  swapEndpoints(): void {
    this.userModifiedOrigin = true;
    const prevOrig = this.origin();
    const prevDest = this.destination();
    this.origin.set(prevDest);
    this.destination.set(prevOrig);
  }

  onDepartureDateChange(event: Event): void {
    const val = (event.target as HTMLInputElement).value;
    if (val) {
      this.departureDate.set(val);
    }
  }

  onDepartureTimeChange(event: Event): void {
    const val = (event.target as HTMLInputElement).value;
    if (val) {
      this.departureTime.set(val);
    }
  }

  shiftDepartureMinutes(deltaMinutes: number): void {
    const [hStr, mStr] = this.departureTime().split(':');
    const h = Number(hStr);
    const m = Number(mStr);
    if (Number.isNaN(h) || Number.isNaN(m)) {
      this.resetDepartureNow();
      return;
    }
    const rawTotal = h * 60 + m + deltaMinutes;
    const dayShift = Math.floor(rawTotal / 1440);
    const total = ((rawTotal % 1440) + 1440) % 1440;
    const nh = String(Math.floor(total / 60)).padStart(2, '0');
    const nm = String(total % 60).padStart(2, '0');
    this.departureTime.set(`${nh}:${nm}`);
    if (dayShift !== 0) {
      const dm = /^(\d{4})-(\d{2})-(\d{2})$/.exec(this.departureDate());
      if (dm) {
        const dt = new Date(Number(dm[1]), Number(dm[2]) - 1, Number(dm[3]) + dayShift);
        const y = String(dt.getFullYear());
        const mo = String(dt.getMonth() + 1).padStart(2, '0');
        const da = String(dt.getDate()).padStart(2, '0');
        this.departureDate.set(`${y}-${mo}-${da}`);
      }
    }
  }

  resetDepartureNow(): void {
    this.departureDate.set(currentLocalDateInput());
    this.departureTime.set(currentLocalTimeInput());
  }

  applyPresetRoute(preset: RegionPreset): void {
    this.presetSub?.unsubscribe();
    this.presetSub = forkJoin({
      origHits: this.locationIndex.searchStations(preset.origin, undefined, 1),
      destHits: this.locationIndex.searchStations(preset.destination, undefined, 1),
    }).subscribe(({ origHits, destHits }) => {
      const origHit = origHits[0];
      const destHit = destHits[0];
      if (!origHit || !destHit) return;
      this.userModifiedOrigin = true;
      this.origin.set({
        kind: 'station',
        label: origHit.station.name,
        subtitle: origHit.station.modes.join(' · ') || 'Transit stop',
        lat: origHit.station.lat,
        lon: origHit.station.lon,
        stationId: origHit.station.id,
        regionId: origHit.station.regionId,
        timezone: origHit.station.timezone,
        modes: origHit.station.modes,
      });
      this.destination.set({
        kind: 'station',
        label: destHit.station.name,
        subtitle: destHit.station.modes.join(' · ') || 'Transit stop',
        lat: destHit.station.lat,
        lon: destHit.station.lon,
        stationId: destHit.station.id,
        regionId: destHit.station.regionId,
        timezone: destHit.station.timezone,
        modes: destHit.station.modes,
      });
    });
  }

  selectItinerary(itinerary: Itinerary): void {
    this.goNav.stop();
    this.selectedItineraryId.set(itinerary.id);
    this.focusedLegId.set(null);
    this.panelView.set('details');
    this.panelCollapsed.set(false);
  }

  startGoMode(): void {
    const trip = this.selectedItinerary();
    if (!trip) return;
    this.focusedLegId.set(null);
    this.goNav.start(trip);
    this.panelView.set('go');
    this.panelCollapsed.set(false);
  }

  endGoMode(): void {
    this.autoResumeGo = false;
    this.goNav.stop();
    this.focusedLegId.set(null);
    this.panelView.set(this.selectedItinerary() ? 'details' : 'planner');
  }

  rerouteFromLivePosition(): void {
    const pos = this.goNav.activePosition();
    const g = this.geoState();
    const lat = pos?.lat ?? g.lat;
    const lon = pos?.lon ?? g.lon;
    if (lat === undefined || lon === undefined) return;
    this.autoResumeGo = true;
    this.userModifiedOrigin = true;
    const tz = this.locationIndex.regionForCoords(lat, lon)?.timezone;
    this.departureDate.set(currentLocalDateInput());
    this.departureTime.set(currentLocalTimeInput());
    this.origin.set({
      kind: 'current_location',
      label: 'Current Location',
      subtitle: `${lat.toFixed(4)}, ${lon.toFixed(4)}`,
      lat,
      lon,
      timezone: tz,
    });
  }

  onGoFollowChanged(follow: boolean): void {
    this.goNav.setFollowUser(follow);
  }

  toggleGoFollow(): void {
    this.goNav.toggleFollowUser();
  }

  toggleGoAudio(): void {
    this.goNav.toggleAudio();
  }

  startGoSimulation(): void {
    this.goNav.startSimulation();
  }

  toggleGoSimPlay(): void {
    this.goNav.toggleSimPlay();
  }

  scrubGoSimulation(ratio: number): void {
    this.goNav.scrubSimulation(ratio);
  }

  exitGoSimulation(): void {
    this.goNav.exitSimulation();
  }

  onGoFocusLeg(legId: string): void {
    this.goNav.setFollowUser(false);
    this.onLegFocused(legId);
  }

  returnToPlanner(): void {
    this.goNav.stop();
    this.panelView.set('planner');
    this.focusedLegId.set(null);
  }

  collapsePanel(): void {
    this.panelCollapsed.set(true);
    this.sheetTall.set(false);
  }

  expandPanel(): void {
    this.panelCollapsed.set(false);
  }

  toggleSheetHeight(): void {
    this.sheetTall.update((v) => !v);
  }

  onLegFocused(legId: string | null): void {
    this.focusedLegId.set(legId);

    if (legId !== null && this.isMobilePortrait() && this.sheetTall()) {
      this.sheetTall.set(false);
    }
  }

  setFlightMode(mode: FlightModePreference): void {
    this.flightMode.set(mode);
    if (mode === 'off') {
      this.userFlight.set(null);
      this.flightDrawerOpen.set(false);
    }
  }

  toggleCheckedBag(): void {
    this.hasCheckedBag.update((v) => !v);
  }

  toggleTrustedTraveler(): void {
    this.trustedTraveler.update((v) => !v);
  }

  toggleFlightDrawer(): void {
    const next = !this.flightDrawerOpen();
    this.flightDrawerOpen.set(next);
    if (next) {
      const aps = this.airportsCatalog();
      const orig = this.origin();
      const dest = this.destination();
      if (orig && aps.length > 0) {
        const nearestDep = this.nearestAirportCode(orig.lat, orig.lon, aps);
        if (nearestDep) this.draftDepIata.set(nearestDep);
      }
      if (dest && aps.length > 0) {
        const nearestArr = this.nearestAirportCode(dest.lat, dest.lon, aps);
        if (nearestArr && nearestArr !== this.draftDepIata()) {
          this.draftArrIata.set(nearestArr);
        }
      }
    }
  }

  onDraftDepChange(event: Event): void {
    this.draftDepIata.set((event.target as HTMLSelectElement).value);
  }

  onDraftArrChange(event: Event): void {
    this.draftArrIata.set((event.target as HTMLSelectElement).value);
  }

  onDraftFlightNumberChange(event: Event): void {
    this.draftFlightNumber.set((event.target as HTMLInputElement).value);
  }

  onDraftFlightTimeChange(event: Event): void {
    this.draftFlightTime.set((event.target as HTMLInputElement).value);
  }

  onDraftDepGateChange(event: Event): void {
    this.draftDepGate.set((event.target as HTMLInputElement).value);
  }

  applyUserFlight(event: Event): void {
    event.preventDefault();
    const depCode = this.draftDepIata().trim().toUpperCase();
    const arrCode = this.draftArrIata().trim().toUpperCase();
    if (!depCode || !arrCode || depCode === arrCode) return;
    const depAp = this.airportsCatalog().find((a) => a.iata === depCode);
    const depIso = dateTimeInputToIso(
      this.departureDate(),
      this.draftFlightTime() || this.departureTime(),
      depAp?.timezone,
    );
    this.flightMode.set('prefer');
    this.userFlight.set({
      departureIata: depCode,
      arrivalIata: arrCode,
      flightNumber: this.draftFlightNumber().trim() || undefined,
      departureTimeIso: depIso,
      departureGate: this.draftDepGate().trim() || undefined,
    });
    this.flightDrawerOpen.set(false);
  }

  clearUserFlight(): void {
    this.userFlight.set(null);
    this.draftFlightNumber.set('');
    this.draftDepGate.set('');
    this.flightDrawerOpen.set(false);
  }

  onGatePinned(pin: GatePinRequest): void {
    const existing = this.userFlight();
    this.flightMode.set('prefer');
    this.userFlight.set({
      departureIata: pin.departureIata,
      arrivalIata: pin.arrivalIata,
      flightNumber: pin.flightNumber ?? existing?.flightNumber,
      departureTimeIso: pin.departureTimeIso,
      arrivalTimeIso: pin.arrivalTimeIso,
      departureGate: pin.gate,
    });
  }

  private nearestAirportCode(
    lat: number,
    lon: number,
    airports: PublicAirportInfo[],
  ): string | null {
    let best: { iata: string; d: number } | null = null;
    for (const ap of airports) {
      const d = Math.hypot(ap.lat - lat, (ap.lon - lon) * Math.cos((lat * Math.PI) / 180));
      if (!best || d < best.d) {
        best = { iata: ap.iata, d };
      }
    }
    return best?.iata ?? null;
  }

  buildPearlNodes(trip: Itinerary): PearlNodeSpec[] {
    const transitLegs = trip.legs.filter((l) => l.mode !== 'walk');
    const firstLeg = trip.legs[0];
    const lastLeg = trip.legs[trip.legs.length - 1];
    const nodes: PearlNodeSpec[] = [
      {
        key: `${trip.id}-start`,
        type: 'start',
        walk: firstLeg?.mode === 'walk' ? 'departure' : null,
        arrival: null,
        departure: trip.departureTimeIso,
      },
    ];

    for (let i = 0; i < trip.transfers.length; i++) {
      const legBefore = transitLegs[i];
      const legAfter = transitLegs[i + 1];
      nodes.push({
        key: `${trip.id}-xfer-${i}`,
        type: 'stop',
        walk: null,
        arrival: legBefore?.to.timeIso ?? null,
        departure: legAfter?.from.timeIso ?? null,
      });
    }

    nodes.push({
      key: `${trip.id}-end`,
      type: 'end',
      walk: lastLeg?.mode === 'walk' ? 'arrival' : null,
      arrival: trip.arrivalTimeIso,
      departure: null,
    });

    return nodes;
  }

  modeIcon(mode: LegMode): string {
    switch (mode) {
      case 'walk':
        return 'walk-small';
      case 'shared_bike':
        return 'bicycle-small';
      case 'tram':
        return 'tram-small';
      case 'bus':
        return 'bus-small';
      case 'ferry':
        return 'ship-steering-wheel-small';
      case 'cable_car':
      case 'funicular':
        return 'cable-car-profile-small';
      case 'flight':
        return 'airplane-small';
      case 'airport_process':
        return 'suitcase-small';
      default:
        return 'train-small';
    }
  }

  formatTime(iso: string): string {
    const match = /^\d{4}-\d{2}-\d{2}T(\d{2}:\d{2}):\d{2}[+-]\d{2}:\d{2}$/.exec(iso);
    if (match) {
      return match[1];
    }
    return new Date(iso).toLocaleTimeString([], {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    });
  }

  formatDuration(sec: number): string {
    const mins = Math.max(1, Math.round(sec / 60));
    if (mins < 60) return `${mins} min`;
    const h = Math.floor(mins / 60);
    const m = mins % 60;
    return m ? `${h}h ${m}m` : `${h}h`;
  }

  formatWalkMins(sec: number): number {
    return Math.max(1, Math.round(sec / 60));
  }

  formatDistance(meters: number): string {
    if (meters < 1000) return `${meters} m`;
    return `${(meters / 1000).toFixed(1)} km`;
  }

  tripMetaSummary(trip: Itinerary): string {
    const parts: string[] = [];
    const xferLabel =
      trip.transfersCount === 0
        ? 'Direct'
        : trip.transfersCount === 1
          ? '1 transfer'
          : `${trip.transfersCount} transfers`;
    if (trip.tag && trip.tag.toLowerCase() !== xferLabel.toLowerCase()) {
      parts.push(trip.tag);
    }
    parts.push(xferLabel);
    if (trip.totalWalkM > 0) {
      parts.push(`${this.formatDistance(trip.totalWalkM)} walk`);
    }
    return parts.join(' · ');
  }

  tripZonesChip(trip: Itinerary): string {
    const zones = trip.ticketing?.zones ?? [];
    if (zones.length === 0) return '';
    if (zones.every((z) => z.startsWith('Zone '))) {
      const letters = zones.map((z) => z.slice(5));
      return letters.length === 1 ? `Zone ${letters[0]}` : `Zones ${letters.join('+')}`;
    }
    const firstPrefix = zones[0].split(' ')[0];
    if (zones.length > 1 && zones.every((z) => z.startsWith(`${firstPrefix} `))) {
      const nums = zones.map((z) => z.slice(firstPrefix.length + 1));
      if (nums.length <= 3) {
        return `${firstPrefix} ${nums.join('+')}`;
      }
      return `${firstPrefix} ${nums.length} zones`;
    }
    return zones[0];
  }

  formatFare(trip: Itinerary): string {
    const ticket = trip.ticketing;
    if (ticket) {
      if (ticket.regularFare <= 0) return '';
      const prefix = ticket.isEstimate ? '~' : '';
      return `${prefix}${ticket.currency} ${ticket.regularFare.toFixed(2)}`;
    }
    if (trip.fareEstimate > 0 && trip.fareCurrency) {
      return `${trip.fareCurrency} ${trip.fareEstimate.toFixed(2)}`;
    }
    return '';
  }
}
