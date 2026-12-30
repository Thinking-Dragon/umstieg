import { Component, computed, inject, output, signal } from '@angular/core';
import { CommonModule } from '@angular/common';
import { SbbClock } from '@sbb-esta/lyne-angular/clock';
import { SbbIcon } from '@sbb-esta/lyne-angular/icon';
import { AuthService } from '../../services/auth.service';
import { LocationIndexService } from '../../services/location-index.service';
import { PlatformService } from '../../services/platform.service';

@Component({
  selector: 'app-auth-modal',
  standalone: true,
  imports: [CommonModule, SbbClock, SbbIcon],
  templateUrl: './auth-modal.html',
  styleUrl: './auth-modal.css',
})
export class AuthModalComponent {
  readonly auth = inject(AuthService);
  readonly platform = inject(PlatformService);
  private readonly locationIndex = inject(LocationIndexService);

  readonly authenticated = output<void>();

  readonly tab = signal<'login' | 'register'>('login');
  readonly email = signal<string>('');
  readonly password = signal<string>('');
  readonly displayName = signal<string>('');
  readonly serverSettingsOpen = signal<boolean>(false);
  readonly serverUrlDraft = signal<string>(this.platform.serverUrl());

  readonly googleProvider = computed(() =>
    this.auth.authConfig().providers.find((p) => p.id === 'google') ?? null,
  );
  readonly canDismiss = computed(
    () => this.auth.authConfig().mode !== 'required' || this.auth.isAuthenticated(),
  );

  setTab(next: 'login' | 'register'): void {
    this.tab.set(next);
    this.auth.error.set(null);
  }

  onEmailInput(ev: Event): void {
    this.email.set((ev.target as HTMLInputElement).value);
  }

  onPasswordInput(ev: Event): void {
    this.password.set((ev.target as HTMLInputElement).value);
  }

  onDisplayNameInput(ev: Event): void {
    this.displayName.set((ev.target as HTMLInputElement).value);
  }

  onServerUrlInput(ev: Event): void {
    this.serverUrlDraft.set((ev.target as HTMLInputElement).value);
  }

  saveServerUrl(): void {
    this.platform.setServerUrl(this.serverUrlDraft());
    this.locationIndex.reloadConfig();
    this.serverSettingsOpen.set(false);
  }

  toggleServerSettings(): void {
    this.serverUrlDraft.set(this.platform.serverUrl());
    this.serverSettingsOpen.update((v) => !v);
  }

  async onSubmit(ev: Event): Promise<void> {
    ev.preventDefault();
    const ok =
      this.tab() === 'register'
        ? await this.auth.registerLocal(this.email(), this.password(), this.displayName())
        : await this.auth.loginLocal(this.email(), this.password());
    if (ok) {
      this.password.set('');
      this.authenticated.emit();
    }
  }

  async onGoogleSignIn(): Promise<void> {
    await this.auth.startGoogleOidc(false);
  }

  onBackdropClick(): void {
    if (this.canDismiss()) {
      this.auth.closeModal();
    }
  }
}
