import { Injectable, signal } from '@angular/core';
import { GeolocationState } from '../models/location.model';

@Injectable({ providedIn: 'root' })
export class GeolocationService {
  readonly state = signal<GeolocationState>({ status: 'idle', watching: false });

  private watchId: number | null = null;

  requestCurrentLocation(): void {
    if (typeof navigator === 'undefined' || !('geolocation' in navigator)) {
      this.state.set({
        status: 'unavailable',
        watching: false,
        errorMessage: 'Geolocation is not supported by this browser.',
      });
      return;
    }

    const prev = this.state();
    if (prev.status !== 'granted') {
      this.state.set({ status: 'requesting', watching: this.watchId !== null });
    }

    navigator.geolocation.getCurrentPosition(
      (position) => {
        this.applyPosition(position);
      },
      (err) => {
        this.applyError(err);
      },
      {
        enableHighAccuracy: true,
        timeout: 9000,
        maximumAge: 60000,
      },
    );
  }

  startWatching(): void {
    if (typeof navigator === 'undefined' || !('geolocation' in navigator)) {
      this.state.set({
        status: 'unavailable',
        watching: false,
        errorMessage: 'Geolocation is not supported by this browser.',
      });
      return;
    }

    if (this.watchId !== null) {
      return;
    }

    const prev = this.state();
    if (prev.status !== 'granted') {
      this.state.set({ status: 'requesting', watching: true });
    } else {
      this.state.set({ ...prev, watching: true });
    }

    this.watchId = navigator.geolocation.watchPosition(
      (position) => {
        this.applyPosition(position);
      },
      (err) => {
        this.applyError(err);
      },
      {
        enableHighAccuracy: true,
        timeout: 12000,
        maximumAge: 2000,
      },
    );
  }

  stopWatching(): void {
    if (
      this.watchId !== null &&
      typeof navigator !== 'undefined' &&
      'geolocation' in navigator
    ) {
      navigator.geolocation.clearWatch(this.watchId);
    }
    this.watchId = null;
    const prev = this.state();
    if (prev.watching) {
      this.state.set({ ...prev, watching: false });
    }
  }

  private applyPosition(position: GeolocationPosition): void {
    const rawHeading = position.coords.heading;
    const headingDeg =
      typeof rawHeading === 'number' && !Number.isNaN(rawHeading) && rawHeading >= 0
        ? rawHeading
        : null;
    const rawSpeed = position.coords.speed;
    const speedMps =
      typeof rawSpeed === 'number' && !Number.isNaN(rawSpeed) && rawSpeed >= 0
        ? rawSpeed
        : null;

    this.state.set({
      status: 'granted',
      lat: position.coords.latitude,
      lon: position.coords.longitude,
      accuracyM: Math.round(position.coords.accuracy),
      headingDeg,
      speedMps,
      timestampMs: position.timestamp || Date.now(),
      watching: this.watchId !== null,
    });
  }

  private applyError(err: GeolocationPositionError): void {
    const prev = this.state();
    if (err.code === err.PERMISSION_DENIED) {
      this.stopWatching();
      this.state.set({
        status: 'denied',
        watching: false,
        errorMessage: 'Location access was declined.',
      });
    } else if (prev.status !== 'granted') {
      this.state.set({
        status: 'unavailable',
        watching: this.watchId !== null,
        errorMessage: 'Could not determine your current position.',
      });
    }
  }
}
