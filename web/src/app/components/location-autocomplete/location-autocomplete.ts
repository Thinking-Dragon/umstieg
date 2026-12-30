import {
  Component,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
  untracked,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import {
  Subject,
  debounceTime,
  distinctUntilChanged,
  forkJoin,
  of,
  switchMap,
  tap,
} from 'rxjs';
import { SbbAutocomplete } from '@sbb-esta/lyne-angular/autocomplete';
import {
  SbbFormField,
  SbbFormFieldClear,
} from '@sbb-esta/lyne-angular/form-field';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import {
  SbbOptGroup,
  SbbOption,
  SbbOptionHint,
} from '@sbb-esta/lyne-angular/option';
import {
  GeolocationState,
  LocationSuggestion,
  PlaceLocation,
  SelectedPlace,
  StationLocation,
} from '../../models/location.model';
import { LocationIndexService } from '../../services/location-index.service';

const CATEGORY_LABELS: Record<string, string> = {
  city: 'City',
  town: 'Town',
  borough: 'Borough',
  neighborhood: 'Neighborhood',
  airport: 'Airport',
  university: 'University',
  hospital: 'Hospital',
  museum: 'Museum',
  mall: 'Shopping',
  store: 'Store',
  supermarket: 'Grocery',
  restaurant: 'Restaurant',
  cafe: 'Café',
  bar: 'Bar',
  hotel: 'Hotel',
  park: 'Park',
  landmark: 'Landmark',
  sports: 'Sports',
  school: 'School',
  library: 'Library',
  cinema: 'Cinema',
  theater: 'Theater',
  pharmacy: 'Pharmacy',
  bank: 'Bank',
  civic: 'Civic',
  venue: 'Venue',
  service: 'Service',
  place: 'Place',
};

@Component({
  selector: 'app-location-autocomplete',
  standalone: true,
  imports: [
    SbbFormField,
    SbbFormFieldClear,
    SbbAutocomplete,
    SbbOptGroup,
    SbbOption,
    SbbOptionHint,
    SbbIcon,
  ],
  templateUrl: './location-autocomplete.html',
  styleUrl: './location-autocomplete.css',
})
export class LocationAutocompleteComponent {
  private readonly locationIndex = inject(LocationIndexService);
  private readonly search$ = new Subject<{
    q: string;
    coords?: { lat: number; lon: number };
    immediate?: boolean;
  }>();

  readonly fieldId = input.required<string>();
  readonly role = input<'origin' | 'destination'>('origin');
  readonly label = input.required<string>();
  readonly placeholder = input<string>('Station, store, or neighborhood');
  readonly selectedPlace = input<SelectedPlace | null>(null);
  readonly geoState = input<GeolocationState>({ status: 'idle' });
  readonly allowCurrentLocation = input<boolean>(true);

  readonly placeSelected = output<SelectedPlace>();
  readonly cleared = output<void>();
  readonly currentLocationRequested = output<void>();

  readonly query = signal<string>('');
  readonly suggestions = signal<LocationSuggestion[]>([]);
  readonly placeSuggestions = signal<PlaceLocation[]>([]);
  readonly searchLoading = signal<boolean>(false);

  readonly prefixIconName = computed(() => {
    if (this.selectedPlace()?.kind === 'current_location') {
      return 'gps-small';
    }
    return this.role() === 'origin'
      ? 'route-circle-start-small'
      : 'route-circle-end-small';
  });

  readonly userCoords = computed(() => {
    const g = this.geoState();
    if (g.status === 'granted' && g.lat !== undefined && g.lon !== undefined) {
      return { lat: g.lat, lon: g.lon };
    }
    return undefined;
  });

  readonly showCurrentLocationOption = computed(() => {
    if (!this.allowCurrentLocation()) return false;
    const q = this.query().trim().toLowerCase();
    const sel = this.selectedPlace();
    if (sel && q === sel.label.toLowerCase()) return true;
    return !q || 'current location'.includes(q) || 'my location'.includes(q);
  });

  readonly groupLabel = computed(() => {
    const q = this.query().trim();
    const sel = this.selectedPlace();
    if (!q || (sel && q === sel.label.trim())) {
      return this.userCoords() ? 'Nearby stations' : 'Major transit hubs';
    }
    return 'Stations';
  });

  constructor() {
    effect(() => {
      const sel = this.selectedPlace();
      if (sel) {
        this.query.set(sel.label);
        untracked(() => {
          this.placeSuggestions.set([]);
          this.searchLoading.set(false);
        });
      }
    });

    this.search$
      .pipe(
        debounceTime(110),
        distinctUntilChanged(
          (a, b) =>
            !a.immediate &&
            !b.immediate &&
            a.q === b.q &&
            a.coords?.lat === b.coords?.lat &&
            a.coords?.lon === b.coords?.lon,
        ),
        tap(() => this.searchLoading.set(true)),
        switchMap(({ q, coords }) =>
          forkJoin({
            stations: this.locationIndex.searchStations(q, coords, q.length >= 2 ? 6 : 8),
            places:
              q.length >= 2
                ? this.locationIndex.searchPlaces(q, coords, 6)
                : of([] as PlaceLocation[]),
          }),
        ),
        takeUntilDestroyed(),
      )
      .subscribe(({ stations, places }) => {
        this.suggestions.set(places.length > 0 ? stations.slice(0, 5) : stations);
        this.placeSuggestions.set(places);
        this.searchLoading.set(false);
      });
  }

  onFocus(): void {
    const trimmed = this.query().trim();
    const sel = this.selectedPlace();
    const effective = sel && trimmed === sel.label.trim() ? '' : trimmed;
    this.search$.next({ q: effective, coords: this.userCoords(), immediate: true });
  }

  onInput(event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    this.query.set(value);
    const trimmed = value.trim();
    const sel = this.selectedPlace();
    if (!trimmed && sel) {
      this.cleared.emit();
    }
    const effective = sel && trimmed === sel.label.trim() ? '' : trimmed;
    this.search$.next({ q: effective, coords: this.userCoords() });
  }

  onClearClick(): void {
    this.query.set('');
    this.suggestions.set([]);
    this.placeSuggestions.set([]);
    this.searchLoading.set(false);
    this.search$.next({ q: '', coords: this.userCoords(), immediate: true });
    this.cleared.emit();
  }

  selectStation(station: StationLocation): void {
    const place: SelectedPlace = {
      kind: 'station',
      label: station.name,
      subtitle: station.modes.join(' · ') || 'Transit stop',
      lat: station.lat,
      lon: station.lon,
      stationId: station.id,
      regionId: station.regionId,
      timezone: station.timezone,
      modes: station.modes,
    };
    this.query.set(station.name);
    this.placeSuggestions.set([]);
    this.placeSelected.emit(place);
  }

  selectPlace(item: PlaceLocation): void {
    const place: SelectedPlace = {
      kind: 'place',
      label: item.name,
      subtitle: this.formatPlaceSubtitle(item),
      lat: item.lat,
      lon: item.lon,
      regionId: item.region,
      category: item.category,
    };
    this.query.set(item.name);
    this.placeSuggestions.set([]);
    this.placeSelected.emit(place);
  }

  selectCurrentLocation(): void {
    this.placeSuggestions.set([]);
    this.currentLocationRequested.emit();
  }

  stationIcon(station: StationLocation): string {
    if (station.modes.includes('Rail') || station.modes.includes('Metro')) {
      return 'train-small';
    }
    if (station.modes.includes('Tram')) return 'tram-small';
    if (station.modes.includes('Ferry')) return 'ship-steering-wheel-small';
    if (station.modes.includes('Lift')) return 'cable-car-profile-small';
    if (station.modes.includes('Bus')) return 'bus-small';
    return 'location-pin-small';
  }

  placeIcon(category: string): string {
    switch (category) {
      case 'airport':
        return 'airplane-small';
      case 'university':
      case 'school':
      case 'library':
        return 'book-small';
      case 'hospital':
      case 'pharmacy':
        return 'medical-facility-small';
      case 'restaurant':
      case 'cafe':
      case 'bar':
        return 'cutlery-small';
      case 'mall':
      case 'store':
      case 'supermarket':
        return 'shopping-cart-small';
      case 'park':
        return 'tree-small';
      case 'museum':
      case 'cinema':
      case 'theater':
        return 'museum-small';
      case 'city':
      case 'town':
      case 'borough':
      case 'neighborhood':
        return 'city-small';
      case 'landmark':
        return 'star-small';
      case 'hotel':
      case 'civic':
      case 'bank':
      case 'service':
      case 'venue':
        return 'house-small';
      default:
        return 'location-pin-small';
    }
  }

  formatOptionMeta(item: LocationSuggestion): string {
    const parts: string[] = [];
    if (item.station.modes.length) {
      parts.push(item.station.modes.slice(0, 3).join(' · '));
    }
    if (item.distanceM !== undefined) {
      parts.push(this.formatDistance(item.distanceM));
    } else if (item.station.regionId) {
      parts.push(this.locationIndex.regionName(item.station.regionId));
    }
    return parts.join(' · ');
  }

  formatPlaceMeta(place: PlaceLocation): string {
    const parts: string[] = [];
    const catLabel = CATEGORY_LABELS[place.category] ?? 'Place';
    parts.push(catLabel);
    if (place.locality) {
      parts.push(place.locality);
    } else if (place.region) {
      parts.push(this.locationIndex.regionName(place.region));
    }
    if (place.distanceM !== undefined) {
      parts.push(this.formatDistance(place.distanceM));
    }
    return parts.join(' · ');
  }

  private formatPlaceSubtitle(place: PlaceLocation): string {
    const catLabel = CATEGORY_LABELS[place.category] ?? 'Place';
    if (place.locality) {
      return `${catLabel} · ${place.locality}`;
    }
    return catLabel;
  }

  private formatDistance(distanceM: number): string {
    return distanceM < 1000
      ? `${distanceM} m`
      : `${(distanceM / 1000).toFixed(1)} km`;
  }
}
