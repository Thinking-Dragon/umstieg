import type { CapacitorConfig } from '@capacitor/cli';

const config: CapacitorConfig = {
  appId: 'net.thinkingcloud.umstieg',
  appName: 'Umstieg',
  webDir: 'dist/umstieg-web/browser',
  server: {
    androidScheme: 'https',
    allowNavigation: ['maps.thinking-cloud.net', 'accounts.google.com'],
  },
  plugins: {
    LocalNotifications: {
      smallIcon: 'ic_stat_icon_config_sample',
      iconColor: '#EB0000',
    },
    PushNotifications: {
      presentationOptions: ['badge', 'sound', 'alert'],
    },
  },
};

export default config;
