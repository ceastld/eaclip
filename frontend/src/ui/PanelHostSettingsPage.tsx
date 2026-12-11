import { Navigate, Route, Routes } from "react-router-dom";
import { PANEL_SETTINGS_ROUTE } from "../core/panelHostTitleBar";
import { SettingsLayout } from "./SettingsPage";

/** Super-panel host settings — isolated from clipboard `/settings/*` routes. */
export function PanelHostSettingsPage(): JSX.Element {
  return (
    <Routes>
      <Route
        index
        element={<SettingsLayout routeBase={PANEL_SETTINGS_ROUTE} embedInPanelHost />}
      />
      <Route path=":configId" element={<Navigate to={PANEL_SETTINGS_ROUTE} replace />} />
      <Route path="*" element={<Navigate to={PANEL_SETTINGS_ROUTE} replace />} />
    </Routes>
  );
}
