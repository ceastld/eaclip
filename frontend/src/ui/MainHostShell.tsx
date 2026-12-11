import { lazy, Suspense, useEffect } from "react";
import { Navigate, Route, Routes, useLocation } from "react-router-dom";

import { CLOUD_SYNC_UI_VISIBLE } from "../core/cloudSyncFeature";
import { clearMainHostSearchQuery } from "../core/mainHostSearchChrome";
import { MAIN_HOST_HOME_ROUTE, MAIN_HOST_SETTINGS_ROUTE } from "../core/mainHostTitleBar";

import { MainHostSidebar } from "./MainHostSidebar";

const CloudSyncPage = lazy(() =>
  import("./CloudSyncPage").then((module) => ({ default: module.CloudSyncPage }))
);
const DocsPage = lazy(() =>
  import("./DocsPage").then((module) => ({ default: module.DocsPage }))
);
const MainHomePage = lazy(() =>
  import("./MainHomePage").then((module) => ({ default: module.MainHomePage }))
);
const MainHostDataPage = lazy(() =>
  import("./MainHostDataPage").then((module) => ({ default: module.MainHostDataPage }))
);
const MainHostSettingsPage = lazy(() =>
  import("./MainHostSettingsPage").then((module) => ({ default: module.MainHostSettingsPage }))
);
const LanSharePage = lazy(() =>
  import("./LanSharePage").then((module) => ({ default: module.LanSharePage }))
);

function MainHostRouteLoading(): JSX.Element {
  return (
    <div className="main-host-route-loading" role="status" aria-live="polite">
      正在打开…
    </div>
  );
}

export function MainHostShell(): JSX.Element {
  const location = useLocation();
  const pathname = location.pathname;

  useEffect(() => {
    if (pathname === MAIN_HOST_HOME_ROUTE) {
      clearMainHostSearchQuery();
    }
  }, [pathname]);

  return (
    <div className="main-host-shell">
      <MainHostSidebar />
      <div className="main-host-content">
        <Suspense fallback={<MainHostRouteLoading />}>
          <Routes>
            <Route path="home" element={<MainHomePage />} />
            <Route path="data" element={<MainHostDataPage />} />
            <Route path="lan" element={<LanSharePage />} />
            <Route path="settings/*" element={<MainHostSettingsPage />} />
            <Route path="docs" element={<DocsPage />} />
            {CLOUD_SYNC_UI_VISIBLE ? (
              <Route path="sync" element={<CloudSyncPage />} />
            ) : (
              <Route path="sync/*" element={<Navigate to={MAIN_HOST_HOME_ROUTE} replace />} />
            )}
            <Route index element={<Navigate to="home" replace />} />
            <Route
              path="*"
              element={
                <Navigate
                  to={
                    pathname.startsWith(`${MAIN_HOST_SETTINGS_ROUTE}`)
                      ? `${MAIN_HOST_SETTINGS_ROUTE}/global`
                      : MAIN_HOST_HOME_ROUTE
                  }
                  replace
                />
              }
            />
          </Routes>
        </Suspense>
      </div>
    </div>
  );
}
