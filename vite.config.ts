import adapter from '@sveltejs/adapter-static';
import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';
import { readFileSync } from 'node:fs';

/* One source of truth for the version: the package manifest, baked in at build
   time so 关于 cannot drift from what was shipped. */
const { version } = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8'));

export default defineConfig({
	define: {
		__APP_VERSION__: JSON.stringify(version)
	},
	plugins: [
		tailwindcss(),
		sveltekit({
			adapter: adapter({
				pages: 'dist',
				assets: 'dist',
				fallback: 'index.html',
				precompress: false,
				strict: false
			})
		})
	],
	build: {
		chunkSizeWarningLimit: 600
	},
	server: {
		proxy: {
			'/favicon.ico': {
				rewrite: () => '/favicon.png',
				changeOrigin: true
			}
		}
	}
});
