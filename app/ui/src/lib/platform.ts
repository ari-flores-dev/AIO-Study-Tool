// Which platform this build targets. The Tauri CLI sets TAURI_ENV_PLATFORM when it builds
// the UI ("android", "ios", "windows", "darwin", "linux").
const platform: string = import.meta.env.TAURI_ENV_PLATFORM ?? "";

/** True in the iOS and Android apps. */
export const isMobile = platform === "android" || platform === "ios";
