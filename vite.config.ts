import adapter from '@sveltejs/adapter-static';
import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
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
