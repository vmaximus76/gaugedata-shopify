import { defineRailway, preserve, project, service, volume } from "railway/iac";

export default defineRailway(() => {
  const gaugedataVolume = volume("gaugedata-volume", { alerts: { usage: { "100": {}, "80": {}, "95": {} } }, allowOnlineResize: true, region: "ams", sizeMB: 500 });
  const dashboard = service("dashboard", {
    replicas: { "ams": 1 },
    rootDirectory: "interface",
    build: { builder: "DOCKERFILE", dockerfilePath: "Dockerfile" },
    env: {
      DASHBOARD_URL: preserve(),
      VITE_SHOPIFY_API_KEY: preserve(),
      VITE_DAEMON_URL: preserve(),
    },
  });
  const gaugedata = service("gaugedata", {
    replicas: { "ams": 1 },
    rootDirectory: "daemon",
    build: { builder: "DOCKERFILE", dockerfilePath: "Dockerfile" },
    volumeMounts: { "/data": gaugedataVolume },
    env: { APP_URL: preserve(), BILLING_TEST_MODE: preserve(), DB_PATH: preserve(), PORT: preserve(), SHOPIFY_API_KEY: preserve(), SHOPIFY_API_SECRET: preserve(), SHOPIFY_SCOPES: preserve() },
  });

  return project("gaugedata", {
    resources: [dashboard, gaugedata, gaugedataVolume],
  });
});
