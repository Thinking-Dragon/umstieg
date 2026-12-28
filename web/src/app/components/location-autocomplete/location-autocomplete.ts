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
  village: 'Village',
  airport: 'Airport',
  mall: 'Shopping center',
  supermarket: 'Supermarket',
  food_store: 'Food store',
  pharmacy: 'Pharmacy',
  store: 'Store',
  university: 'University',
  hospital: 'Hospital',
  library: 'Library',
  culture: 'Culture',
  museum: 'Museum',
  market: 'Market',
  civic: 'Civic',
  restaurant: 'Restaurant',
  cafe: 'Café',
  bar: 'Bar',
  food: 'Food',
  school: 'School',
  bank: 'Bank',
  service: 'Service',
  venue: 'Venue',
  landmark: 'Landmark',
  hotel: 'Hotel',
  park: 'Park',
  sports: 'Sports',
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
  private readonly placeSearch$ = new Subject<{
    q: string;
    coords?: { lat: number; lon: number };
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
  readonly placeSuggestions = signal<PlaceLocation[]>([]);
  readonly placesLoading = signal<boolean>(false);
  readonly indexLoaded = this.locationIndex.loaded;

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

  readonly suggestions = computed<LocationSuggestion[]>(() => {
    if (!this.indexLoaded()) return [];
    const q = this.query();
    const sel = this.selectedPlace();
    const effectiveQuery = sel && q.trim() === sel.label.trim() ? '' : q;
    const limit = this.placeSuggestions().length > 0 ? 5 : 9;
    return this.locationIndex.search(effectiveQuery, this.userCoords(), limit);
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
          this.placesLoading.set(false);
        });
      }
    });

    this.placeSearch$
      .pipe(
        debounceTime(120),
        distinctUntilChanged(
          (a, b) =>
            a.q === b.q &&
            a.coords?.lat === b.coords?.lat &&
            a.coords?.lon === b.coords?.lon,
        ),
        tap(({ q }) => {
          if (q.length < 2) {
            this.placesLoading.set(false);
          } else {
            this.placesLoading.set(true);
          }
        }),
        switchMap(({ q, coords }) =>
          q.length < 2 ? of([]) : this.locationIndex.searchPlaces(q, coords, 6),
        ),
        takeUntilDestroyed(),
      )
      .subscribe((hits) => {
        this.placeSuggestions.set(hits);
        this.placesLoading.set(false);
      });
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
    this.placeSearch$.next({ q: effective, coords: this.userCoords() });
  }

  onClearClick(): void {
    this.query.set('');
    this.placeSuggestions.set([]);
    this.placesLoading.set(false);
    this.placeSearch$.next({ q: '' });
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
      didok: station.didok,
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
      case 'city':
      case 'town':
      case 'borough':
      case 'neighborhood':
      case 'village':
        return 'city-small';
      case 'airport':
        return 'airplane-small';
      case 'supermarket':
      case 'food_store':
      case 'market':
        return 'shopping-cart-small';
      case 'mall':
      case 'store':
        return 'shopping-bag-small';
      case 'cafe':
      case 'bar':
        return 'cup-hot-small';
      case 'restaurant':
      case 'food':
        return 'cutlery-small';
      case 'hospital':
      case 'pharmacy':
        return 'medical-facility-small';
      case 'park':
      case 'sports':
        return 'building-tree-small';
      case 'museum':
      case 'culture':
      case 'library':
      case 'university':
      case 'school':
        return 'museum-small';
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
    } else if (item.station.didok) {
      parts.push(item.station.didok);
    }
    return parts.join(' · ');
  }

  formatPlaceMeta(place: PlaceLocation): string {
    const parts: string[] = [];
    const catLabel = CATEGORY_LABELS[place.category] ?? 'Place';
    parts.push(catLabel);
    if (place.locality) {
      parts.push(place.locality);
    } else if (place.region === 'CA-QC') {
      parts.push('Greater Montreal');
    } else if (place.region === 'CH') {
      parts.push('Switzerland');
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
