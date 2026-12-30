self.addEventListener('install', () => {
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(self.clients.claim());
});

self.addEventListener('push', (event) => {
  let data = {};
  try {
    data = event.data ? event.data.json() : {};
  } catch {
    data = { title: 'Umstieg Travel Alert', body: event.data ? event.data.text() : '' };
  }
  const title = data.title || 'Umstieg · Time to depart';
  const body = data.body || 'Tap to check live status and start Go mode.';
  const openUrl = data.openUrl || (data.tripId ? `/go/${data.tripId}` : '/');

  event.waitUntil(
    self.registration.showNotification(title, {
      body,
      tag: data.tripId || 'umstieg-trip',
      renotify: true,
      data: { openUrl },
      actions: [{ action: 'go', title: 'Start Go Mode' }],
    }),
  );
});

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const openUrl = (event.notification.data && event.notification.data.openUrl) || '/';
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((clients) => {
      for (const client of clients) {
        if ('focus' in client) {
          client.focus();
          client.postMessage({ type: 'UMSTIEG_OPEN_URL', url: openUrl });
          return;
        }
      }
      if (self.clients.openWindow) {
        return self.clients.openWindow(openUrl);
      }
      return undefined;
    }),
  );
});
