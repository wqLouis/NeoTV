<script lang="ts">
	import { API_SITES } from '#lib/api/constants';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { themeStore, type Theme } from '#lib/stores/theme.svelte';
	import { systemPaletteStore } from '#lib/stores/palette.svelte';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { pickDownloadFolder } from '#lib/api/downloads';
	import { isAndroidHost } from '#lib/utils/reveal';
	import { modalStore } from '#lib/stores/modal.svelte';
	import SettingsGroup from '#lib/ui/SettingsGroup.svelte';
	import SettingsRow from '#lib/ui/SettingsRow.svelte';
	import AnimeRulesSettings from '#lib/mods/anime/AnimeRulesSettings.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextField from '#lib/ui/TextField.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import { onMount } from 'svelte';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { platform } from '@tauri-apps/plugin-os';
	import { Plus } from 'phosphor-svelte';
	import { TrashSimple } from 'phosphor-svelte';
	import { toast } from 'svelte-sonner';
	import { applyWindowDecorations } from '#lib/utils/window-chrome';
	import { UI_SCALE_OPTIONS } from '#lib/utils/ui-scale';
	import { formatBytes } from '#lib/utils/format';

	/* Only desktop windows own a title bar; Android/iOS have no decorations. */
	let canUseSystemDecorations = $state(false);
	/* Only the Android host can turn the screen; elsewhere the row is hidden. */
	let canRotate = $state(false);
	/* The desktop shell is an escape hatch for a touch device; on a fine pointer
	   it is already what you get, so the row would be a switch with no effect. */
	let canUseDesktopLayout = $state(false);
	/* Android keeps downloads inside the app's own storage, so a folder picker
	   there would promise a place the viewer cannot open. */
	let canChooseDownloadFolder = $state(false);
	let folderBusy = $state(false);
	onMount(() => {
		canChooseDownloadFolder = isTauri() && !isAndroidHost();
		if (canChooseDownloadFolder) void downloadsStore.loadDirectory();
		if (typeof window !== 'undefined') {
			canUseDesktopLayout = !isTauri() || window.matchMedia('(pointer: coarse)').matches;
		}
		if (!isTauri()) return;
		try {
			const current = platform();
			canUseSystemDecorations = current === 'linux' || current === 'macos' || current === 'windows';
			canRotate = current === 'android';
		} catch {
			canUseSystemDecorations = false;
		}
	});

	/** The folder picker: the platform's own dialog, then the Rust side remembers it. */
	async function chooseDownloadFolder() {
		if (folderBusy) return;
		folderBusy = true;
		try {
			const chosen = await pickDownloadFolder();
			if (!chosen) return;
			await downloadsStore.chooseDirectory(chosen);
			toast.success('下载位置已更新', { description: chosen });
		} catch (error) {
			toast.error('无法设置下载位置', {
				description: error instanceof Error ? error.message : String(error)
			});
		} finally {
			folderBusy = false;
		}
	}

	async function resetDownloadFolder() {
		if (folderBusy) return;
		folderBusy = true;
		try {
			const folder = await downloadsStore.chooseDirectory(null);
			toast.success('已恢复默认下载位置', { description: folder });
		} catch (error) {
			toast.error('无法恢复默认下载位置', {
				description: error instanceof Error ? error.message : String(error)
			});
		} finally {
			folderBusy = false;
		}
	}

	async function toggleSystemDecorations(enabled: boolean) {
		settingsStore.setUseSystemDecorations(enabled);
		await applyWindowDecorations(enabled);
		toast.success(enabled ? '已启用系统窗口装饰' : '已使用应用内窗口控件');
	}

	let customName = $state('');
	let customUrl = $state('');
	let cacheInfo = $state<{ mem: number; disk: number; diskCount: number } | null>(null);
	let cacheBusy = $state(false);

	async function refreshCache() {
		if (!isTauri()) return;
		try {
			const stats = await invoke<{
				mem_size: number;
				disk_size: number;
				disk_count: number;
			}>('cache_stats');
			cacheInfo = { mem: stats.mem_size, disk: stats.disk_size, diskCount: stats.disk_count };
		} catch (error) {
			console.error('[Settings] cache_stats failed:', error);
		}
	}

	async function clearCache() {
		if (!isTauri() || cacheBusy) return;
		cacheBusy = true;
		try {
			await invoke('cache_clear');
			await invoke('speed_cache_clear_all');
			await refreshCache();
			toast.success('缓存已清除');
		} catch (error) {
			console.error('[Settings] cache_clear failed:', error);
			toast.error('清除缓存失败');
		} finally {
			cacheBusy = false;
		}
	}

	onMount(refreshCache);

	const themeOptions: { value: Theme; label: string }[] = [
		{ value: 'light', label: '浅色' },
		{ value: 'dark', label: '深色' },
		{ value: 'system', label: '跟随系统' }
	];

	const builtinApis = Object.entries(API_SITES).filter(([, site]) => !site.adult);

	function confirmRemoveCustomApi(index: number, name: string) {
		modalStore.show({
			title: `删除自定义片源「${name}」`,
			content: '删除后需要重新填写接口地址才能再次使用。',
			confirmText: '删除片源',
			cancelText: '取消',
			onConfirm: () => {
				settingsStore.removeCustomApi(index);
				toast.success('已删除自定义片源');
			}
		});
	}

	function addCustomApi() {
		const name = customName.trim();
		let url = customUrl.trim();
		if (!name || !url) {
			toast.warning('名称和接口地址都需要填写');
			return;
		}
		if (!/^https?:\/\//.test(url)) url = `https://${url}`;
		try {
			new URL(url);
		} catch {
			toast.warning('接口地址不是有效的网址');
			return;
		}
		settingsStore.addCustomApi({ api: url.replace(/\/$/, ''), name });
		customName = '';
		customUrl = '';
		toast.success('已添加自定义片源');
	}

	function resetSettings() {
		modalStore.show({
			title: '恢复默认设置？',
			content: '主题、片源选择和播放偏好都会回到初始状态。收藏与观看记录不会被删除。',
			confirmText: '恢复默认',
			cancelText: '取消',
			onConfirm: () => {
				settingsStore.reset();
				themeStore.setTheme('system');
				toast.success('已恢复默认设置');
			}
		});
	}
</script>

<div class="mx-auto w-full max-w-xl px-5 pt-4 pb-16">
	<header class="mb-4">
		<h1 class="text-title-1 text-label">设置</h1>
		<p class="mt-0.5 text-[11px] text-label-3">外观、播放与片源</p>
	</header>

	<SettingsGroup title="外观">
		<SettingsRow label="主题">
			{#snippet trailing()}
				<SegmentedControl
					options={themeOptions}
					value={themeStore.current}
					onchange={(value) => themeStore.setTheme(value)}
					label="主题"
				/>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="界面缩放" description="按比例放大文字、控件与间距，适合平板与远距离观看">
			{#snippet trailing()}
				<Select
					value={settingsStore.uiScale}
					options={UI_SCALE_OPTIONS}
					onchange={(value) => settingsStore.setUiScale(value)}
					label="界面缩放"
					size="sm"
				/>
			{/snippet}
		</SettingsRow>
		{#if canUseDesktopLayout}
			<SettingsRow
				label="桌面布局"
				description="平板上改用侧边栏与工具条，固定筛选等桌面操作才有位置"
			>
				{#snippet trailing()}
					<Switch
						label="桌面布局"
						checked={settingsStore.desktopLayout}
						onchange={(value) => settingsStore.setDesktopLayout(value)}
					/>
				{/snippet}
			</SettingsRow>
		{/if}
		{#if systemPaletteStore.available}
			<SettingsRow
				label={systemPaletteStore.full ? '系统配色' : '强调色'}
				description={systemPaletteStore.full
					? '窗口、表面、文字与强调色都取自系统壁纸的 Material You 配色'
					: '跟随系统强调色，代替播放器的琥珀色'}
			>
				{#snippet trailing()}
					<div class="flex items-center gap-2">
						<span class="flex items-center gap-1" aria-hidden="true">
							{#each systemPaletteStore.swatches as swatch, index (index)}
								<span
									class="size-2.5 rounded-full ring-1 ring-black/25"
									style="background-color: {swatch}"
								></span>
							{/each}
						</span>
						<Switch
							label={systemPaletteStore.full ? '跟随系统配色' : '跟随系统强调色'}
							checked={settingsStore.followSystemAccent}
							onchange={(value) => settingsStore.setFollowSystemAccent(value)}
						/>
					</div>
				{/snippet}
			</SettingsRow>
		{/if}
		{#if canUseSystemDecorations}
			<SettingsRow
				label="系统窗口装饰"
				description="使用系统标题栏与窗口按钮，并隐藏左上角自绘的红绿灯"
			>
				{#snippet trailing()}
					<Switch
						label="系统窗口装饰"
						checked={settingsStore.useSystemDecorations}
						onchange={(value) => toggleSystemDecorations(value)}
					/>
				{/snippet}
			</SettingsRow>
		{/if}
		<SettingsRow label="视觉效果" description="精简会关闭透明材质与页面转场，Linux 下明显更流畅">
			{#snippet trailing()}
				<SegmentedControl
					options={[
						{ value: 'auto' as const, label: '自动' },
						{ value: 'on' as const, label: '精简' },
						{ value: 'off' as const, label: '完整' }
					]}
					value={settingsStore.reduceEffects}
					onchange={(value) => settingsStore.setReduceEffects(value)}
					label="视觉效果"
				/>
			{/snippet}
		</SettingsRow>
	</SettingsGroup>

	<SettingsGroup title="播放">
		<SettingsRow label="自动播放" description="打开影片后立即开始播放">
			{#snippet trailing()}
				<Switch
					label="自动播放"
					checked={settingsStore.autoplayEnabled}
					onchange={(value) => settingsStore.setAutoplayEnabled(value)}
				/>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="自动连播" description="一集结束后接着播放下一集">
			{#snippet trailing()}
				<Switch
					label="自动连播"
					checked={settingsStore.autoplayNextEpisode}
					onchange={(value) => settingsStore.setAutoplayNextEpisode(value)}
				/>
			{/snippet}
		</SettingsRow>
		{#if canRotate}
			<SettingsRow label="播放时横屏" description="进入视频后转到横屏并锁定，退出时恢复">
				{#snippet trailing()}
					<Switch
						label="播放时横屏"
						checked={settingsStore.landscapeOnPlay}
						onchange={(value) => settingsStore.setLandscapeOnPlay(value)}
					/>
				{/snippet}
			</SettingsRow>
		{/if}
		<SettingsRow label="画面" description="适应不裁边，裁切裁边，拉伸变形">
			{#snippet trailing()}
				<SegmentedControl
					options={[
						{ value: 'contain' as const, label: '适应' },
						{ value: 'cover' as const, label: '裁切' },
						{ value: 'fill' as const, label: '拉伸' }
					]}
					value={settingsStore.fit}
					onchange={(value) => settingsStore.setFit(value)}
					label="画面"
				/>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="广告过滤" description="播放列表中的广告片段会被跳过">
			{#snippet trailing()}
				<Switch
					label="广告过滤"
					checked={settingsStore.adFilteringEnabled}
					onchange={(value) => settingsStore.setAdFilteringEnabled(value)}
				/>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="内容过滤" description="隐藏搜索结果中的成人内容">
			{#snippet trailing()}
				<Switch
					label="内容过滤"
					checked={settingsStore.yellowFilterEnabled}
					onchange={(value) => settingsStore.setYellowFilterEnabled(value)}
				/>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="解说过滤" description="跳过预告片、解说与片段类结果">
			{#snippet trailing()}
				<Switch
					label="解说过滤"
					checked={settingsStore.commentaryFilterEnabled}
					onchange={(value) => settingsStore.setCommentaryFilterEnabled(value)}
				/>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="缓存上限" description="预取片段占用的内存上限">
			{#snippet trailing()}
				<Select
					value={settingsStore.preloaderCacheSizeMB}
					onchange={(value) => settingsStore.setPreloaderCacheSizeMB(value)}
					label="缓存上限"
					size="sm"
					options={[128, 256, 512, 1024].map((size) => ({
						value: size,
						label: `${size} MB`
					}))}
				/>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="预加载线程" description="同时预取片段的并发数">
			{#snippet trailing()}
				<Select
					value={settingsStore.preloaderWorkerCount}
					onchange={(value) => settingsStore.setPreloaderWorkerCount(value)}
					label="预加载线程"
					size="sm"
					options={[2, 4, 6, 8, 12].map((count) => ({ value: count, label: `${count}` }))}
				/>
			{/snippet}
		</SettingsRow>
		{#if isTauri()}
			<SettingsRow
				label="缓存占用"
				description={cacheInfo
					? `${formatBytes(cacheInfo.mem)} 内存 · ${formatBytes(cacheInfo.disk)} 磁盘（${cacheInfo.diskCount} 项）`
					: '正在读取缓存信息…'}
			>
				{#snippet trailing()}
					<button
						type="button"
						disabled={cacheBusy}
						onclick={clearCache}
						class="press tap h-7 rounded-[7px] bg-fill px-2.5 text-[11.5px] font-medium text-label transition-colors hover:bg-fill-2 disabled:opacity-40"
					>
						清除
					</button>
				{/snippet}
			</SettingsRow>
		{/if}
	</SettingsGroup>

	{#if canChooseDownloadFolder}
		<SettingsGroup title="下载">
			<SettingsRow label="保存位置" description={downloadsStore.directory || '正在读取下载位置…'}>
				{#snippet trailing()}
					<div class="flex items-center gap-1.5">
						{#if downloadsStore.customDirectory}
							<button
								type="button"
								disabled={folderBusy}
								onclick={resetDownloadFolder}
								class="press tap h-7 rounded-[7px] px-2 text-[11.5px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label disabled:opacity-40"
							>
								默认
							</button>
						{/if}
						<button
							type="button"
							disabled={folderBusy}
							onclick={chooseDownloadFolder}
							class="press tap h-7 rounded-[7px] bg-fill px-2.5 text-[11.5px] font-medium text-label transition-colors hover:bg-fill-2 disabled:opacity-40"
						>
							更改…
						</button>
					</div>
				{/snippet}
			</SettingsRow>
			<SettingsRow
				label="已下载的文件"
				description="改到新文件夹只影响之后的下载；已完成的文件留在原来的位置，仍会出现在下载列表里"
			/>
		</SettingsGroup>
	{/if}

	<SettingsGroup title="片源">
		{#each builtinApis as [key, site] (key)}
			<SettingsRow label={site.name} description={site.api.replace(/^https?:\/\//, '')}>
				{#snippet trailing()}
					<Switch
						label={site.name}
						checked={settingsStore.selectedApis.includes(key)}
						onchange={() => settingsStore.toggleApi(key)}
					/>
				{/snippet}
			</SettingsRow>
		{/each}
	</SettingsGroup>

	<SettingsGroup title="自定义片源">
		{#each settingsStore.customApis as api, index (api.api)}
			<SettingsRow label={api.name} description={api.api}>
				{#snippet trailing()}
					<button
						type="button"
						aria-label={`删除 ${api.name}`}
						onclick={() => confirmRemoveCustomApi(index, api.name)}
						class="press relative grid size-7 place-items-center rounded-control bg-fill text-label-2 transition-colors after:absolute after:inset-0 after:content-[''] hover:text-bad-text pointer-coarse:size-11"
					>
						<TrashSimple size={12} aria-hidden="true" />
					</button>
				{/snippet}
			</SettingsRow>
		{/each}

		<form
			class="flex flex-col gap-3 px-4 pt-3 pb-4 sm:flex-row sm:items-end"
			onsubmit={(event) => {
				event.preventDefault();
				addCustomApi();
			}}
		>
			<TextField
				label="片源名称"
				placeholder="例如 我的片源"
				bind:value={customName}
				class="sm:w-44"
			/>
			<TextField
				label="接口地址"
				placeholder="https://example.com/api.php/provide/vod"
				bind:value={customUrl}
				inputmode="url"
				monospace
				class="flex-1"
				onsubmit={() => addCustomApi()}
			/>
			<button
				type="submit"
				class="press tap inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-[8px] bg-accent px-3.5 text-[12px] font-semibold text-accent-label"
			>
				<Plus size={11} weight="bold" aria-hidden="true" />
				添加
			</button>
		</form>
	</SettingsGroup>

	<AnimeRulesSettings />

	<SettingsGroup title="关于">
		<SettingsRow label="NeoTV" description="免费、无账号的在线视频搜索与播放客户端">
			{#snippet trailing()}
				<span class="tnum text-[11px] text-label-3">{__APP_VERSION__}</span>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="开源项目" description="github.com/wqLouis/NeoTV">
			{#snippet trailing()}
				<a
					href="https://github.com/wqLouis/NeoTV"
					target="_blank"
					rel="noreferrer"
					class="control relative rounded-[5px] px-2 py-0.5 text-[11px] text-label-2 transition-colors after:absolute after:inset-0 after:rounded-[5px] after:content-[''] hover:text-label pointer-coarse:after:-inset-[13px]"
				>
					打开
				</a>
			{/snippet}
		</SettingsRow>
		<SettingsRow label="内容来源" description="视频来自第三方接口，本应用不存储任何影片">
			{#snippet trailing()}
				<span class="text-[11px] text-label-3">开源声明</span>
			{/snippet}
		</SettingsRow>
		<button
			type="button"
			onclick={resetSettings}
			class="tap flex w-full items-center px-4 py-2.5 text-left text-subhead text-bad-text transition-colors hover:bg-fill/50 pointer-coarse:min-h-11"
		>
			恢复默认设置
		</button>
	</SettingsGroup>
</div>
