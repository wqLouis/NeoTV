<script lang="ts">
	/**
	 * 番剧规则 as a first-class settings section.
	 *
	 * The rule engine is configured from 设置 rather than the browse tab: the
	 * repository the rules are fetched from, the mirror, updates, and the
	 * installed list with its per-rule switch. Import/export stay in the rule
	 * manager so there is exactly one place that touches rule JSON.
	 */
	import { onMount, untrack } from 'svelte';
	import {
		ArrowClockwise,
		DeviceMobile,
		SlidersHorizontal,
		Storefront,
		Trash,
		WarningCircle
	} from 'phosphor-svelte';
	import { toast } from 'svelte-sonner';
	import { modalStore } from '#lib/stores/modal.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Select from '#lib/ui/Select.svelte';
	import SettingsGroup from '#lib/ui/SettingsGroup.svelte';
	import SettingsRow from '#lib/ui/SettingsRow.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import TextField from '#lib/ui/TextField.svelte';
	import { animeApi, describeAnimeError, isDesktop, toAnimeError } from './api';
	import { animeRulesStore } from './rules.svelte';
	import RuleManagerDialog from './RuleManagerDialog.svelte';
	import RuleShopDialog from './RuleShopDialog.svelte';
	import { DEFAULT_REPO_URL, MIRRORS, type AnimeError, type Mirror, type RuleEntry } from './types';

	/* The rules need the desktop shell; the browser preview renders a notice. */
	const desktop = isDesktop();

	let shopOpen = $state(false);
	let managerOpen = $state(false);
	/* Opens the manager straight on its import pane. */
	let importRequest = $state(false);

	let repoUrl = $state(DEFAULT_REPO_URL);
	let repoDraft = $state(DEFAULT_REPO_URL);
	let mirror = $state<Mirror>('direct');
	let repoError = $state('');
	let settingsLoading = $state(desktop);
	let settingsError = $state<AnimeError | null>(null);
	let savingSettings = $state(false);
	let updating = $state(false);
	let shopWasOpen = false;

	const settingsFailure = $derived(describeAnimeError(settingsError));
	const rulesFailure = $derived(describeAnimeError(animeRulesStore.error));
	const mirrorInfo = $derived(MIRRORS.find((entry) => entry.value === mirror) ?? MIRRORS[0]);

	function normaliseMirror(value: string): Mirror {
		return MIRRORS.some((entry) => entry.value === value) ? (value as Mirror) : 'direct';
	}

	function isRepoUrl(value: string): boolean {
		try {
			const url = new URL(value);
			return url.protocol === 'http:' || url.protocol === 'https:';
		} catch {
			return false;
		}
	}

	async function loadSettings() {
		settingsLoading = true;
		settingsError = null;
		try {
			const saved = await animeApi.getSettings();
			repoUrl = saved.repoUrl || DEFAULT_REPO_URL;
			repoDraft = repoUrl;
			mirror = normaliseMirror(saved.mirror);
		} catch (cause) {
			settingsError = toAnimeError(cause);
		} finally {
			settingsLoading = false;
		}
	}

	/** Persist the repository; Enter and blur both land here. */
	async function saveRepo(next?: string) {
		if (savingSettings) return;
		const value = (next ?? repoDraft).trim() || DEFAULT_REPO_URL;
		if (!isRepoUrl(value)) {
			repoError = '仓库地址要以 http:// 或 https:// 开头';
			return;
		}
		repoError = '';
		repoDraft = value;
		if (settingsError) return;
		if (value === repoUrl) return;
		savingSettings = true;
		try {
			await animeApi.setSettings({ repoUrl: value, mirror });
			repoUrl = value;
			toast.success('已保存');
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error('无法保存仓库地址', { description: describeAnimeError(failure).title });
		} finally {
			savingSettings = false;
		}
	}

	async function chooseMirror(value: Mirror) {
		if (savingSettings || value === mirror) return;
		const previous = mirror;
		mirror = value;
		savingSettings = true;
		try {
			await animeApi.setSettings({ repoUrl: repoUrl || DEFAULT_REPO_URL, mirror: value });
			toast.success('已保存');
		} catch (cause) {
			mirror = previous;
			const failure = toAnimeError(cause);
			toast.error('无法保存下载镜像', { description: describeAnimeError(failure).title });
		} finally {
			savingSettings = false;
		}
	}

	async function updateAll() {
		if (updating) return;
		updating = true;
		try {
			const updated = await animeApi.updateAll({ repoUrl, mirror });
			await animeRulesStore.refresh();
			toast.success(updated.length > 0 ? `已更新 ${updated.length} 条规则` : '规则已是最新');
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error('无法更新规则', { description: describeAnimeError(failure).title });
		} finally {
			updating = false;
		}
	}

	async function toggleRule(entry: RuleEntry, value: boolean) {
		try {
			await animeRulesStore.setEnabled(entry.id, value);
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error('无法切换规则', { description: describeAnimeError(failure).title });
		}
	}

	function confirmDelete(entry: RuleEntry) {
		modalStore.show({
			title: `删除「${entry.rule.name}」？`,
			content: '规则文件会从本地移除，随时可以从规则库重新安装。',
			confirmText: '删除',
			cancelText: '取消',
			onConfirm: () => void remove(entry)
		});
	}

	async function remove(entry: RuleEntry) {
		try {
			await animeRulesStore.remove(entry.id);
			toast.success(`已删除 ${entry.rule.name}`);
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error('无法删除规则', { description: describeAnimeError(failure).title });
		}
	}

	function openImport() {
		importRequest = true;
		managerOpen = true;
	}

	onMount(() => {
		if (!desktop) return;
		void loadSettings();
		void animeRulesStore.refresh();
	});

	/* The shop can change the repository; re-read it once it closes. */
	$effect(() => {
		if (shopOpen) {
			shopWasOpen = true;
			return;
		}
		if (!shopWasOpen) return;
		shopWasOpen = false;
		untrack(() => void loadSettings());
	});
</script>

<SettingsGroup title="番剧">
	{#if !desktop}
		<div class="flex items-start gap-3 px-4 py-4">
			<div class="grid size-9 shrink-0 place-items-center rounded-full bg-fill-2 text-label-2">
				<DeviceMobile size={17} aria-hidden="true" />
			</div>
			<div class="min-w-0">
				<p class="text-[13px] text-label">请在桌面应用中使用</p>
				<p class="mt-1 text-[11.5px] leading-relaxed text-label-3">
					番剧规则要抓取站点页面，并在内嵌页面里嗅探真正的播放流，浏览器预览里没有这层能力。
				</p>
			</div>
		</div>
	{:else}
		<SettingsRow
			label="规则"
			description={animeRulesStore.loading && !animeRulesStore.loaded
				? '正在读取已安装的规则…'
				: `已安装 ${animeRulesStore.rules.length} 条 · 启用 ${animeRulesStore.enabled.length} 条`}
		>
			{#snippet trailing()}
				<div class="flex items-center gap-1.5">
					<Button variant="secondary" size="md" class="tap" onclick={() => (shopOpen = true)}>
						<Storefront size={12} aria-hidden="true" />
						规则库
					</Button>
					<Button variant="secondary" size="md" class="tap" onclick={() => (managerOpen = true)}>
						<SlidersHorizontal size={12} aria-hidden="true" />
						管理
					</Button>
				</div>
			{/snippet}
		</SettingsRow>

		{#if settingsError}
			<div class="flex items-start gap-3 px-4 py-4">
				<WarningCircle size={17} class="mt-px shrink-0 text-bad" aria-hidden="true" />
				<div class="min-w-0 flex-1">
					<p class="text-[13px] text-label">{settingsFailure.title}</p>
					<p class="mt-1 text-[11.5px] leading-relaxed text-label-3">{settingsFailure.detail}</p>
					<Button
						variant="secondary"
						size="sm"
						class="tap mt-2"
						onclick={() => void loadSettings()}
					>
						重试
					</Button>
				</div>
			</div>
		{:else}
			<!-- Repository address: saved on blur or Enter, never on every keystroke. -->
			<div
				class="px-4 pt-3 pb-3"
				onfocusout={(event) => {
					if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
					void saveRepo();
				}}
			>
				<TextField
					label="规则仓库"
					bind:value={repoDraft}
					type="url"
					inputmode="url"
					monospace
					placeholder={DEFAULT_REPO_URL}
					description="Kazumi 兼容仓库的 index.json 所在目录"
					error={repoError}
					disabled={settingsLoading || savingSettings}
					onsubmit={() => void saveRepo()}
				/>
				<div class="mt-1.5 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
					<button
						type="button"
						disabled={settingsLoading || savingSettings}
						onclick={() => void saveRepo(DEFAULT_REPO_URL)}
						class="press tap inline-flex h-7 shrink-0 items-center rounded-[7px] px-2 text-[11px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label disabled:opacity-35"
					>
						恢复默认
					</button>
					{#if savingSettings}
						<Spinner class="size-3 shrink-0 text-label-3" label="正在保存" />
					{/if}
					<span class="min-w-0 flex-1 truncate font-mono text-[10.5px] text-label-3">
						{DEFAULT_REPO_URL}
					</span>
				</div>
			</div>

			<SettingsRow label="下载镜像" description={mirrorInfo.description}>
				{#snippet trailing()}
					<Select
						value={mirror}
						options={MIRRORS.map((entry) => ({ value: entry.value, label: entry.label }))}
						label="下载镜像"
						size="sm"
						onchange={(value) => void chooseMirror(value)}
					/>
				{/snippet}
			</SettingsRow>

			<SettingsRow label="更新全部" description="从仓库取回每条已安装规则的最新版本">
				{#snippet trailing()}
					<Button
						variant="secondary"
						size="md"
						class="tap"
						disabled={updating || animeRulesStore.rules.length === 0}
						onclick={() => void updateAll()}
					>
						{#if updating}
							<Spinner class="size-3" label="正在更新规则" />
						{:else}
							<ArrowClockwise size={12} aria-hidden="true" />
						{/if}
						{updating ? '正在更新…' : '更新全部'}
					</Button>
				{/snippet}
			</SettingsRow>
		{/if}

		{#if animeRulesStore.loading && !animeRulesStore.loaded}
			{#each ['a', 'b'] as key (key)}
				<div class="px-4 py-3.5" aria-hidden="true">
					<div class="skeleton h-3 w-1/3 rounded-full"></div>
					<div class="skeleton mt-2 h-2.5 w-1/2 rounded-full"></div>
				</div>
			{/each}
		{:else if animeRulesStore.rules.length === 0}
			{#if animeRulesStore.error}
				<div class="flex items-start gap-3 px-4 py-4">
					<WarningCircle size={17} class="mt-px shrink-0 text-bad" aria-hidden="true" />
					<div class="min-w-0 flex-1">
						<p class="text-[13px] text-label">{rulesFailure.title}</p>
						<p class="mt-1 text-[11.5px] leading-relaxed text-label-3">{rulesFailure.detail}</p>
						<Button
							variant="secondary"
							size="sm"
							class="tap mt-2"
							onclick={() => void animeRulesStore.refresh()}
						>
							重试
						</Button>
					</div>
				</div>
			{:else}
				<div class="px-4 py-4">
					<div class="flex items-start gap-3">
						<div
							class="grid size-9 shrink-0 place-items-center rounded-full bg-fill-2 text-label-2"
						>
							<Storefront size={17} aria-hidden="true" />
						</div>
						<div class="min-w-0">
							<p class="text-[13px] text-label">还没有安装番剧规则</p>
							<p class="mt-1 text-[11.5px] leading-relaxed text-label-3">
								一条番剧规则指向一个站点：它决定去哪里搜索、怎么解析剧集和播放地址。
							</p>
						</div>
					</div>
					<div class="mt-3 ml-12 flex flex-wrap items-center gap-2">
						<Button variant="primary" size="md" class="tap" onclick={() => (shopOpen = true)}>
							<Storefront size={12} weight="fill" aria-hidden="true" />
							从规则库安装
						</Button>
						<Button variant="secondary" size="md" class="tap" onclick={openImport}>
							导入 JSON
						</Button>
					</div>
				</div>
			{/if}
		{:else}
			{#each animeRulesStore.rules as entry (entry.id)}
				<SettingsRow
					label={entry.rule.name}
					description={`v${entry.rule.version || '?'} · ${entry.sourceRepo ?? '本地导入'}`}
				>
					{#snippet trailing()}
						<div class="flex items-center gap-1.5">
							{#if updating}
								<Spinner
									class="size-3.5 shrink-0 text-label-3"
									label={`正在更新 ${entry.rule.name}`}
								/>
							{/if}
							<Switch
								checked={entry.enabled}
								disabled={updating}
								label={`启用 ${entry.rule.name}`}
								onchange={(value) => void toggleRule(entry, value)}
							/>
							<button
								type="button"
								disabled={updating}
								aria-label={`删除 ${entry.rule.name}`}
								onclick={() => confirmDelete(entry)}
								class="press tap inline-flex h-7 items-center gap-1 rounded-full px-2 text-[11px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-bad disabled:opacity-35"
							>
								<Trash size={12} aria-hidden="true" />
								删除
							</button>
						</div>
					{/snippet}
				</SettingsRow>
			{/each}
		{/if}
	{/if}
</SettingsGroup>

<RuleShopDialog bind:open={shopOpen} />
<RuleManagerDialog bind:open={managerOpen} bind:importRequest onshop={() => (shopOpen = true)} />
