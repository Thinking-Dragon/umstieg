import { Injectable, signal } from '@angular/core';
import { GeolocationState } from '../models/location.model';

@Injectable({ providedIn: 'root' })
export class GeolocationService {
  readonly state = signal<GeolocationState>({ status: 'idle' });

  requestCurrentLocation(): void {
    if (typeof navigator === 'undefined' || !('geolocation' in navigator)) {
      this.state.set({
        status: 'unavailable',
        errorMessage: 'Geolocation is not supported by this browser.',
      });
      return;
    }

    this.state.set({ status: 'requesting' });

    navigator.geolocation.getCurrentPosition(
      (position) => {
        this.state.set({
          status: 'granted',
          lat: position.coords.latitude,
          lon: position.coords.longitude,
          accuracyM: Math.round(position.coords.accuracy),
        });
      },
      (err) => {
        if (err.code === err.PERMISSION_DENIED) {
          this.state.set({
            status: 'denied',
            errorMessage: 'Location access was declined.',
          });
        } else {
          this.state.set({
            status: 'unavailable',
            errorMessage: 'Could not determine your current position.',
          });
        }
      },
      {
        enableHighAccuracy: true,
        timeout: 9000,
        maximumAge: 60000,
      },
    );
  }
}
