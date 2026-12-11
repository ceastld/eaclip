/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Dev: backend local API port (must match IntelliTools appsettings / proxy). */
  readonly INTELLITOOLS_LOCAL_API_PORT?: string;
  readonly VITE_INTELLITOOLS_LOCAL_API_PORT?: string;
}
