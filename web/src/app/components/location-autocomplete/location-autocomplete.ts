import {
  Component,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
} from '@angular/core';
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
  SelectedPlace,
  StationLocation,
} from '../../models/location.model';
import { LocationIndexService } from '../../services/location-index.service';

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

  readonly fieldId = input.required<string>();
  readonly role = input<'origin' | 'destination'>('origin');
  readonly label = input.required<string>();
  readonly placeholder = input<string>('Search Swiss station or stop...');
  readonly selectedPlace = input<SelectedPlace | null>(null);
  readonly geoState = input<GeolocationState>({ status: 'idle' });
  readonly allowCurrentLocation = input<boolean>(true);

  readonly placeSelected = output<SelectedPlace>();
  readonly cleared = output<void>();
  readonly currentLocationRequested = output<void>();

  readonly query = signal<string>('');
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
    return this.locationIndex.search(effectiveQuery, this.userCoords(), 9);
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
      return this.userCoords()
        ? 'Nearby & major Swiss hubs'
        : 'Major Swiss transit hubs';
    }
    return 'Matching stations';
  });

  constructor() {
    effect(() => {
      const sel = this.selectedPlace();
      if (sel) {
        this.query.set(sel.label);
      }
    });
  }

  onInput(event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    this.query.set(value);
    if (!value.trim() && this.selectedPlace()) {
      this.cleared.emit();
    }
  }

  onClearClick(): void {
    this.query.set('');
    this.cleared.emit();
  }

  selectStation(station: StationLocation): void {
    const place: SelectedPlace = {
      kind: 'station',
      label: station.name,
      subtitle: station.didok
        ? `DiDok ${station.didok} · ${station.modes.join(', ') || 'Transit'}`
        : station.modes.join(', ') || 'Transit stop',
      lat: station.lat,
      lon: station.lon,
      stationId: station.id,
      didok: station.didok,
      modes: station.modes,
    };
    this.query.set(station.name);
    this.placeSelected.emit(place);
  }

  selectCurrentLocation(): void {
    this.currentLocationRequested.emit();
  }

  stationIcon(station: StationLocation): string {
    if (station.modes.includes('Rail')) return 'train-small';
    if (station.modes.includes('Tram')) return 'tram-small';
    if (station.modes.includes('Ferry')) return 'ship-steering-wheel-small';
    if (station.modes.includes('Lift')) return 'cable-car-profile-small';
    if (station.modes.includes('Bus')) return 'bus-small';
    return 'location-pin-small';
  }

  formatOptionMeta(item: LocationSuggestion): string {
    const parts: string[] = [];
    if (item.station.modes.length) {
      parts.push(item.station.modes.slice(0, 3).join(' · '));
    }
    if (item.distanceM !== undefined) {
      parts.push(
        item.distanceM < 1000
          ? `${item.distanceM} m`
          : `${(item.distanceM / 1000).toFixed(1)} km`,
      );
    } else if (item.station.didok) {
      parts.push(item.station.didok);
    }
    return parts.join(' · ');
  }
}
