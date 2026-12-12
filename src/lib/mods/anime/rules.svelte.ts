/**
 * Installed-rule state for the anime panel.
 *
 * One module-level store so the status strip, the rule manager and the shop's
 * install actions all read the same list: installing a rule in the shop must
 * make it appear in the strip without a page reload.
 */
import { animeApi, toAnimeError } from './api';
import type { AnimeError, RuleEntry } from './types';

function createAnimeRulesStore() {
	let rules = $state<RuleEntry[]>([]);
	let loading = $state(false);
	let loaded = $state(false);
	let error = $state<AnimeError | null>(null);
	let pending = false;

	const enabled = $derived(rules.filter((entry) => entry.enabled));

	return {
		get rules() {
			return rules;
		},
		get enabled() {
			return enabled;
		},
		get loading() {
			return loading;
		},
		get loaded() {
			return loaded;
		},
		get error() {
			return error;
		},
		/** Replace the list with the backend's, keeping the last good list on failure. */
		async refresh() {
			if (pending) return;
			pending = true;
			loading = true;
			error = null;
			try {
				rules = await animeApi.listRules();
				loaded = true;
			} catch (cause) {
				error = toAnimeError(cause);
			} finally {
				pending = false;
				loading = false;
			}
		},
		/** Toggle one rule optimistically, then keep the backend's answer. */
		async setEnabled(id: string, value: boolean) {
			const previous = rules;
			rules = rules.map((entry) => (entry.id === id ? { ...entry, enabled: value } : entry));
			try {
				const saved = await animeApi.setRuleEnabled(id, value);
				rules = rules.map((entry) => (entry.id === id ? saved : entry));
			} catch (cause) {
				rules = previous;
				error = toAnimeError(cause);
				throw cause;
			}
		},
		async remove(id: string) {
			const previous = rules;
			rules = rules.filter((entry) => entry.id !== id);
			try {
				await animeApi.deleteRule(id);
			} catch (cause) {
				rules = previous;
				error = toAnimeError(cause);
				throw cause;
			}
		},
		/** Names of the rules currently allowed to search. */
		get enabledIds() {
			return enabled.map((entry) => entry.id);
		}
	};
}

export const animeRulesStore = createAnimeRulesStore();
