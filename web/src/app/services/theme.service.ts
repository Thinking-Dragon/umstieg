import { Injectable, OnDestroy, signal } from '@angular/core';

@Injectable({ providedIn: 'root' })
export class ThemeService implements OnDestroy {
  private mediaQuery: MediaQueryList | null = null;
  private readonly onChange = (e: MediaQueryListEvent): void => {
    this.isDark.set(e.matches);
  };

  readonly isDark = signal<boolean>(false);

  constructor() {
    if (typeof window === 'undefined') return;

    const params = new URLSearchParams(window.location.search);
    const forced = params.get('theme');
    const html = document.documentElement;

    if (forced === 'dark' || forced === 'light') {
      html.classList.remove('sbb-light-dark', 'sbb-light', 'sbb-dark');
      html.classList.add(forced === 'dark' ? 'sbb-dark' : 'sbb-light');
      this.isDark.set(forced === 'dark');
      return;
    }

    html.classList.remove('sbb-light', 'sbb-dark');
    html.classList.add('sbb-light-dark');

    if ('matchMedia' in window) {
      this.mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
      this.isDark.set(this.mediaQuery.matches);
      this.mediaQuery.addEventListener('change', this.onChange);
    }
  }

  ngOnDestroy(): void {
    this.mediaQuery?.removeEventListener('change', this.onChange);
  }
}
