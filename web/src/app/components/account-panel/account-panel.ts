import { Component, computed, inject, signal } from '@angular/core';
import { CommonModule } from '@angular/common';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { AuthService } from '../../services/auth.service';
import { LocationIndexService } from '../../services/location-index.service';
import { PlatformService } from '../../services/platform.service';
import { SavedTripsService } from '../../services/saved-trips.service';

@Component({
  selector: 'app-account-panel',
  standalone: true,
  imports: [CommonModule, SbbIcon],
  templateUrl: './account-panel.html',
  styleUrl: './account-panel.css',
})
export class AccountPanelComponent {
  readonly auth = inject(AuthService);
  readonly savedTrips = inject(SavedTripsService);
  readonly platform = inject(PlatformService);
  private readonly locationIndex = inject(LocationIndexService);

  readonly nameDraft = signal<string>('');
  readonly editingName = signal<boolean>(false);
  readonly serverDraft = signal<string>(this.platform.serverUrl());
  readonly statusMessage = signal<string | null>(null);

  readonly googleProviderEnabled = computed(() =>
    this.auth.authConfig().providers.some((p) => p.id === 'google'),
  );
  readonly googleLinked = computed(
    () =>
      this.auth
        .user()
        ?.identities.some((id) => id.provider === 'google') ?? false,
  );
  readonly initials = computed(() => {
    const name = this.auth.user()?.displayName || this.auth.user()?.email || 'U';
    return name
      .split(/\s+/)
      .slice(0, 2)
      .map((p) => p[0]?.toUpperCase() || '')
      .join('');
  });

  startEditName(): void {
    this.nameDraft.set(this.auth.user()?.displayName || '');
    this.editingName.set(true);
  }

  onNameInput(ev: Event): void {
    this.nameDraft.set((ev.target as HTMLInputElement).value);
  }

  async saveName(): Promise<void> {
    const ok = await this.auth.updateDisplayName(this.nameDraft());
    this.editingName.set(false);
    if (ok) {
      this.statusMessage.set('Display name updated.');
    }
  }

  async enablePush(): Promise<void> {
    const ok = await this.savedTrips.enableNotifications();
    this.statusMessage.set(
      ok
        ? 'Travel-day notifications enabled on this device.'
        : 'Could not enable notifications on this device.',
    );
  }

  onServerInput(ev: Event): void {
    this.serverDraft.set((ev.target as HTMLInputElement).value);
  }

  saveServerUrl(): void {
    this.platform.setServerUrl(this.serverDraft());
    this.locationIndex.reloadConfig();
    this.statusMessage.set('Backend server updated.');
  }

  async linkGoogle(): Promise<void> {
    await this.auth.startGoogleOidc(true);
  }

  async signOut(): Promise<void> {
    this.savedTrips.stopNotificationPolling();
    await this.auth.logout();
    this.savedTrips.trips.set([]);
  }
}
