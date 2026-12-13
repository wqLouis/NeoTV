// See https://svelte.dev/docs/kit/types#app.d.ts
// for information about these interfaces
declare global {
	/* Baked in by vite.config.ts from package.json. */
	const __APP_VERSION__: string;

	namespace App {
		// interface Error {}
		// interface Locals {}
		// interface PageData {}
		// interface PageState {}
		// interface Platform {}
	}

	interface Window {
		__TAURI__?: {
			tauri?: {
				invoke: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
			};
		};
	}
}

export {};
