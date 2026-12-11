import { Navigate, Route, Routes } from "react-router-dom";
import { MAIN_HOST_DATA_ROUTE, MAIN_HOST_SETTINGS_ROUTE } from "../core/mainHostTitleBar";
import { MainHostTextActionSettingsPage } from "./MainHostTextActionSettingsPage";
import { SettingsLayout } from "./SettingsPage";
import { MOBILE_SYNC_UI_VISIBLE } from "../core/mobileSyncFeature";

/** Main window settings — isolated from clipboard `/settings/*` routes. */
export function MainHostSettingsPage(): JSX.Element {
  return (
    <Routes>
      <Route
        index
        element={<SettingsLayout routeBase={MAIN_HOST_SETTINGS_ROUTE} embedInMainHost />}
      />
      <Route
        path="explorer"
        element={<Navigate to={`${MAIN_HOST_SETTINGS_ROUTE}/user`} replace />}
      />
      <Route path="dataLocation" element={<Navigate to={MAIN_HOST_DATA_ROUTE} replace />} />
      <Route path="textAction" element={<MainHostTextActionSettingsPage />} />
      <Route path="mobileSync" element={MOBILE_SYNC_UI_VISIBLE
        ? <SettingsLayout routeBase={MAIN_HOST_SETTINGS_ROUTE} embedInMainHost />
        : <Navigate to={`${MAIN_HOST_SETTINGS_ROUTE}/global`} replace />} />
      <Route
        path="menu_window"
        element={<Navigate to={`${MAIN_HOST_SETTINGS_ROUTE}/menu_global`} replace />}
      />
      <Route path="hotkeys" element={<Navigate to={`${MAIN_HOST_SETTINGS_ROUTE}/trigger`} replace />} />
      <Route
        path=":configId"
        element={<SettingsLayout routeBase={MAIN_HOST_SETTINGS_ROUTE} embedInMainHost />}
      />
      <Route path="*" element={<Navigate to={MAIN_HOST_SETTINGS_ROUTE} replace />} />
    </Routes>
  );
}
