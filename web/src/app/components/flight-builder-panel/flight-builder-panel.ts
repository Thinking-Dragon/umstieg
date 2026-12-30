import { Component, computed, inject, input, output, signal } from '@angular/core';
import { CommonModule } from '@angular/common';
import { firstValueFrom } from 'rxjs';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { SbbLoadingIndicator } from '@sbb-esta/lyne-angular/loading-indicator';
import {
  BookedFlightLegInput,
  LayoverValidation,
  MultiLegFlightRouteResponse,
  SavedFlightLegRecord,
} from '../../models/account.model';
import { GeolocationState, SelectedPlace } from '../../models/location.model';
import { Itinerary, PublicAirportInfo } from '../../models/routing.model';
import { RoutingService } from '../../services/routing.service';
import { LocationAutocompleteComponent } from '../location-autocomplete/location-autocomplete';

export interface FlightLegDraft {
  id: number;
  flightNumber: string;
  airlineName: string;
  departureIata: string;
  arrivalIata: string;
  date: string;
  departureTime: string;
  arrivalTime: string;
  departureGate: string;
  bookingRef: string;
  lookupStatus: string;
  lookingUp: boolean;
}

export interface FlightProposalSelection {
  itineraries: Itinerary[];
  selected: Itinerary;
  origin: SelectedPlace;
  destination: SelectedPlace;
  flights: SavedFlightLegRecord[];
}

function defaultTomorrowDate(): string {
  const d = new Date(Date.now() + 86_400_000);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

@Component({
  selector: 'app-flight-builder-panel',
  standalone: true,
  imports: [
    CommonModule,
    SbbIcon,
    SbbLoadingIndicator,
    LocationAutocompleteComponent,
  ],
  templateUrl: './flight-builder-panel.html',
  styleUrl: './flight-builder-panel.css',
})
export class FlightBuilderPanelComponent {
  private readonly routing = inject(RoutingService);

  readonly airports = input<PublicAirportInfo[]>([]);
  readonly geoState = input<GeolocationState>({ status: 'idle' });
  readonly savingTrip = input<boolean>(false);

  readonly proposalsGenerated = output<FlightProposalSelection>();
  readonly proposalPreviewed = output<FlightProposalSelection>();
  readonly saveProposalRequested = output<FlightProposalSelection>();
  readonly useCurrentLocation = output<'origin' | 'destination'>();

  private nextLegId = 2;

  readonly legs = signal<FlightLegDraft[]>([
    {
      id: 1,
      flightNumber: 'AC 870',
      airlineName: 'Air Canada',
      departureIata: 'YUL',
      arrivalIata: 'ZRH',
      date: defaultTomorrowDate(),
      departureTime: '17:50',
      arrivalTime: '',
      departureGate: 'C52',
      bookingRef: '',
      lookupStatus: '',
      lookingUp: false,
    },
  ]);

  readonly origin = signal<SelectedPlace | null>(null);
  readonly destination = signal<SelectedPlace | null>(null);
  readonly hasCheckedBag = signal<boolean>(true);
  readonly trustedTraveler = signal<boolean>(false);

  readonly isBuilding = signal<boolean>(false);
  readonly buildError = signal<string | null>(null);
  readonly result = signal<MultiLegFlightRouteResponse | null>(null);
  readonly selectedProposalId = signal<string | null>(null);

  readonly canAddLeg = computed(() => this.legs().length < 6);
  readonly canGenerate = computed(
    () =>
      !this.isBuilding() &&
      this.legs().length > 0 &&
      this.origin() !== null &&
      this.destination() !== null,
  );

  setOrigin(place: SelectedPlace): void {
    this.origin.set(place);
    this.buildError.set(null);
  }

  setDestination(place: SelectedPlace): void {
    this.destination.set(place);
    this.buildError.set(null);
  }

  clearOrigin(): void {
    this.origin.set(null);
  }

  clearDestination(): void {
    this.destination.set(null);
  }

  addLeg(): void {
    const current = this.legs();
    if (current.length >= 6) {
      return;
    }
    const prev = current[current.length - 1];
    const nextDepIata = prev?.arrivalIata || 'YUL';
    const nextArrIata = nextDepIata === 'ZRH' ? 'GVA' : 'ZRH';
    const [hStr, mStr] = (prev?.departureTime || '14:00').split(':');
    const nextHour = (Number(hStr || 14) + 3) % 24;
    const nextDepTime = `${String(nextHour).padStart(2, '0')}:${mStr || '00'}`;
    this.legs.set([
      ...current,
      {
        id: this.nextLegId++,
        flightNumber: '',
        airlineName: '',
        departureIata: nextDepIata,
        arrivalIata: nextArrIata,
        date: prev?.date || defaultTomorrowDate(),
        departureTime: nextDepTime,
        arrivalTime: '',
        departureGate: '',
        bookingRef: prev?.bookingRef || '',
        lookupStatus: '',
        lookingUp: false,
      },
    ]);
  }

  removeLeg(id: number): void {
    const current = this.legs();
    if (current.length <= 1) {
      return;
    }
    this.legs.set(current.filter((l) => l.id !== id));
  }

  updateLegField(
    id: number,
    field: keyof FlightLegDraft,
    value: string,
  ): void {
    this.legs.set(
      this.legs().map((leg) =>
        leg.id === id ? { ...leg, [field]: value } : leg,
      ),
    );
  }

  onTextInput(id: number, field: keyof FlightLegDraft, ev: Event): void {
    const val = (ev.target as HTMLInputElement | HTMLSelectElement).value;
    this.updateLegField(id, field, val);
  }

  async lookupLeg(leg: FlightLegDraft): Promise<void> {
    const fn = leg.flightNumber.trim();
    if (!fn) {
      return;
    }
    this.legs.set(
      this.legs().map((l) =>
        l.id === leg.id ? { ...l, lookingUp: true, lookupStatus: '' } : l,
      ),
    );
    try {
      const resp = await firstValueFrom(
        this.routing.lookupFlight({
          flightNumber: fn,
          date: leg.date,
          departureIata: leg.departureIata,
          arrivalIata: leg.arrivalIata,
        }),
      );
      this.legs.set(
        this.legs().map((l) => {
          if (l.id !== leg.id) {
            return l;
          }
          const depTime = resp.departureTimeIso
            ? this.extractClock(resp.departureTimeIso)
            : l.departureTime;
          const arrTime = resp.arrivalTimeIso
            ? this.extractClock(resp.arrivalTimeIso)
            : l.arrivalTime;
          const status = resp.foundLive
            ? `Live: ${resp.airlineName} (${resp.status})`
            : resp.estimatedDurationMin
              ? `${resp.airlineName} · Est. ${Math.floor(resp.estimatedDurationMin / 60)}h ${resp.estimatedDurationMin % 60}m`
              : `${resp.airlineName} · Manual schedule`;
          return {
            ...l,
            flightNumber: resp.flightNumber || l.flightNumber,
            airlineName: resp.airlineName || l.airlineName,
            departureIata: resp.departureIata || l.departureIata,
            arrivalIata: resp.arrivalIata || l.arrivalIata,
            departureTime: depTime,
            arrivalTime: arrTime,
            departureGate: resp.departureGate || l.departureGate,
            lookupStatus: status,
            lookingUp: false,
          };
        }),
      );
    } catch {
      this.legs.set(
        this.legs().map((l) =>
          l.id === leg.id
            ? { ...l, lookingUp: false, lookupStatus: 'Lookup unavailable · enter times manually' }
            : l,
        ),
      );
    }
  }

  loadTwoLegExample(): void {
    const tomorrow = defaultTomorrowDate();
    this.legs.set([
      {
        id: this.nextLegId++,
        flightNumber: 'AC 8715',
        airlineName: 'Air Canada',
        departureIata: 'YQB',
        arrivalIata: 'YUL',
        date: tomorrow,
        departureTime: '14:15',
        arrivalTime: '15:10',
        departureGate: '26',
        bookingRef: 'UMSTG2',
        lookupStatus: 'Air Canada · Est. 55m',
        lookingUp: false,
      },
      {
        id: this.nextLegId++,
        flightNumber: 'LX 87',
        airlineName: 'SWISS',
        departureIata: 'YUL',
        arrivalIata: 'ZRH',
        date: tomorrow,
        departureTime: '17:50',
        arrivalTime: '',
        departureGate: 'C52',
        bookingRef: 'UMSTG2',
        lookupStatus: 'SWISS · Transatlantic',
        lookingUp: false,
      },
    ]);
    this.origin.set({
      kind: 'place',
      label: 'Château Frontenac',
      subtitle: 'Québec City',
      lat: 46.8119,
      lon: -71.2052,
      regionId: 'CA-QC-QB',
      timezone: 'America/Toronto',
    });
    this.destination.set({
      kind: 'station',
      label: 'Luzern',
      subtitle: 'Switzerland',
      lat: 47.05018,
      lon: 8.31018,
      regionId: 'CH',
      timezone: 'Europe/Zurich',
    });
    this.buildError.set(null);
  }

  layoverAfter(index: number): LayoverValidation | null {
    return (
      this.result()?.layovers.find((lv) => lv.afterLegIndex === index) ?? null
    );
  }

  async generateProposals(): Promise<void> {
    const orig = this.origin();
    const dest = this.destination();
    if (!orig || !dest) {
      this.buildError.set('Select both your starting address and your final destination.');
      return;
    }
    this.isBuilding.set(true);
    this.buildError.set(null);
    try {
      const flights: BookedFlightLegInput[] = this.legs().map((leg) => ({
        flightNumber: leg.flightNumber.trim() || undefined,
        departureIata: leg.departureIata,
        arrivalIata: leg.arrivalIata,
        departureTimeIso: `${leg.date}T${leg.departureTime || '12:00'}:00`,
        arrivalTimeIso: leg.arrivalTime
          ? `${leg.date}T${leg.arrivalTime}:00`
          : undefined,
        departureGate: leg.departureGate.trim() || undefined,
        bookingRef: leg.bookingRef.trim() || undefined,
      }));

      const resp = await firstValueFrom(
        this.routing.planFromFlights({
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
          flights,
          hasCheckedBag: this.hasCheckedBag(),
          trustedTraveler: this.trustedTraveler(),
        }),
      );
      this.result.set(resp);
      if (resp.itineraries.length > 0) {
        const first = resp.itineraries[0];
        this.selectedProposalId.set(first.id);
        this.proposalsGenerated.emit({
          itineraries: resp.itineraries,
          selected: first,
          origin: orig,
          destination: dest,
          flights: this.buildSavedFlightLegs(first),
        });
      } else {
        this.buildError.set('No door-to-door proposal could be composed for these airports.');
      }
    } catch (err) {
      const msg = (err as { error?: { error?: string } })?.error?.error;
      this.buildError.set(msg || 'Failed to build flight itinerary.');
    } finally {
      this.isBuilding.set(false);
    }
  }

  selectProposal(trip: Itinerary, openDetails: boolean): void {
    const resp = this.result();
    const orig = this.origin();
    const dest = this.destination();
    if (!resp || !orig || !dest) {
      return;
    }
    this.selectedProposalId.set(trip.id);
    const payload: FlightProposalSelection = {
      itineraries: resp.itineraries,
      selected: trip,
      origin: orig,
      destination: dest,
      flights: this.buildSavedFlightLegs(trip),
    };
    if (openDetails) {
      this.proposalPreviewed.emit(payload);
    } else {
      this.proposalsGenerated.emit(payload);
    }
  }

  saveProposal(trip: Itinerary, ev: Event): void {
    ev.stopPropagation();
    const resp = this.result();
    const orig = this.origin();
    const dest = this.destination();
    if (!resp || !orig || !dest) {
      return;
    }
    this.saveProposalRequested.emit({
      itineraries: resp.itineraries,
      selected: trip,
      origin: orig,
      destination: dest,
      flights: this.buildSavedFlightLegs(trip),
    });
  }

  formatTime(iso: string): string {
    const m = iso.match(/T(\d{2}:\d{2})/);
    return m ? m[1] : iso.slice(11, 16);
  }

  formatDuration(sec: number): string {
    const totalMin = Math.max(1, Math.round(sec / 60));
    const h = Math.floor(totalMin / 60);
    const m = totalMin % 60;
    return h > 0 ? `${h}h ${m}m` : `${m}m`;
  }

  modeIcon(mode: string): string {
    if (mode === 'flight') return 'airplane-small';
    if (mode === 'walk') return 'walk-small';
    if (mode === 'bus') return 'bus-small';
    if (mode === 'tram') return 'tram-small';
    if (mode === 'airport_process') return 'clock-small';
    return 'train-small';
  }

  private extractClock(iso: string): string {
    const m = iso.match(/T(\d{2}:\d{2})/);
    return m ? m[1] : '12:00';
  }

  private buildSavedFlightLegs(trip: Itinerary): SavedFlightLegRecord[] {
    const draftLegs = this.legs();
    const flightLegs = trip.legs.filter((l) => l.mode === 'flight');
    return flightLegs.map((leg, idx) => {
      const draft = draftLegs[idx];
      const fn = leg.flightMeta?.flightNumber || draft?.flightNumber || '';
      const carrier = fn.replace(/[^A-Za-z]/g, '').slice(0, 2).toUpperCase();
      return {
        legOrder: idx,
        carrierIata: carrier,
        flightNumber: fn,
        depIata: leg.flightMeta?.departureIata || draft?.departureIata || '',
        arrIata: leg.flightMeta?.arrivalIata || draft?.arrivalIata || '',
        schedDepUtc: leg.from.timeIso,
        schedArrUtc: leg.to.timeIso,
        terminal: leg.flightMeta?.departureTerminal || '',
        gate: leg.flightMeta?.departureGate || draft?.departureGate || '',
        bookingRef: draft?.bookingRef || '',
      };
    });
  }
}
