<script lang="ts">
	/*
	 * The player's one slider. The value is read from the same box the fill and
	 * the thumb are drawn in, so the thumb always sits under the pointer (a
	 * native range input insets its track by half a thumb and drifts at the
	 * ends). Pointers preview; the parent commits on release.
	 */
	interface Props {
		value: number;
		max: number;
		label: string;
		valueText?: string;
		buffered?: number;
		variant?: 'progress' | 'volume';
		keyStep?: number;
		keyStepShift?: number;
		formatTime?: (seconds: number) => string;
		onInput?: (value: number) => void;
		onCommit?: (value: number) => void;
		onPreview?: (value: number | null) => void;
		class?: string;
	}

	let {
		value,
		max,
		label,
		valueText = undefined,
		buffered = 0,
		variant = 'progress',
		keyStep = 5,
		keyStepShift = 30,
		formatTime,
		onInput,
		onCommit,
		onPreview,
		class: className = ''
	}: Props = $props();

	let trackEl = $state<HTMLDivElement | null>(null);
	let dragging = $state(false);
	let preview = $state<number | null>(null);
	let hover = $state<number | null>(null);

	const isProgress = $derived(variant === 'progress');
	const shown = $derived(preview ?? value);
	const playedPct = $derived(max > 0 ? Math.min(100, Math.max(0, (shown / max) * 100)) : 0);
	const bufferedPct = $derived(
		max > 0 ? Math.min(100, Math.max(playedPct, (buffered / max) * 100)) : 0
	);
	const hoverPct = $derived(
		max > 0 && hover !== null ? Math.min(100, Math.max(0, (hover / max) * 100)) : null
	);
	const previewTime = $derived(dragging ? preview : hover);
	const previewPct = $derived(
		max > 0 && previewTime !== null ? Math.min(100, Math.max(0, (previewTime / max) * 100)) : null
	);

	function ratioAt(clientX: number): number {
		const rect = trackEl?.getBoundingClientRect();
		if (!rect || rect.width <= 0) return 0;
		return Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
	}

	function setPreview(next: number | null) {
		preview = next;
		onPreview?.(next);
	}

	function handlePointerDown(event: PointerEvent) {
		if (max <= 0) return;
		event.preventDefault();
		dragging = true;
		hover = null;
		const next = ratioAt(event.clientX) * max;
		setPreview(next);
		onInput?.(next);
		(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
	}

	function handlePointerMove(event: PointerEvent) {
		if (max <= 0) return;
		const next = ratioAt(event.clientX) * max;
		if (dragging) {
			setPreview(next);
			onInput?.(next);
		} else if (event.pointerType === 'mouse') {
			hover = next;
		}
	}

	function handlePointerUp(event: PointerEvent) {
		if (!dragging) return;
		dragging = false;
		const target = preview;
		setPreview(null);
		hover = event.pointerType === 'mouse' ? hover : null;
		if (target !== null) onCommit?.(target);
	}

	function handlePointerLeave() {
		if (!dragging) hover = null;
	}

	function handleKeydown(event: KeyboardEvent) {
		if (max <= 0) return;
		let next: number;
		switch (event.key) {
			case 'ArrowLeft':
			case 'ArrowDown':
				next = shown - keyStep;
				break;
			case 'ArrowRight':
			case 'ArrowUp':
				next = shown + keyStep;
				break;
			case 'PageDown':
				next = shown - keyStepShift;
				break;
			case 'PageUp':
				next = shown + keyStepShift;
				break;
			case 'Home':
				next = 0;
				break;
			case 'End':
				next = max;
				break;
			default:
				return;
		}
		event.preventDefault();
		event.stopPropagation();
		const clamped = Math.min(max, Math.max(0, next));
		onInput?.(clamped);
		onCommit?.(clamped);
	}
</script>

<div
	class="group pointer-events-auto relative flex touch-none items-center select-none {isProgress
		? 'h-7 pointer-coarse:h-9'
		: 'h-6'} {className}"
	role="slider"
	tabindex={max > 0 ? 0 : -1}
	aria-label={label}
	aria-orientation="horizontal"
	aria-valuemin={0}
	aria-valuemax={Math.round(max * 100) / 100}
	aria-valuenow={Math.round(shown * 100) / 100}
	aria-valuetext={valueText}
	aria-disabled={max <= 0}
	onpointerdown={handlePointerDown}
	onpointermove={handlePointerMove}
	onpointerup={handlePointerUp}
	onpointercancel={handlePointerUp}
	onpointerleave={handlePointerLeave}
	onkeydown={handleKeydown}
>
	<div bind:this={trackEl} class="relative mx-1.5 h-1 flex-1">
		<div class="absolute inset-0 rounded-full bg-white/18"></div>
		{#if isProgress}
			<div
				class="absolute inset-y-0 left-0 rounded-full bg-white/30"
				style="width: {bufferedPct}%"
			></div>
			{#if hoverPct !== null && !dragging}
				<div
					class="absolute inset-y-0 rounded-full bg-white/25"
					style="left: {Math.min(playedPct, hoverPct)}%; width: {Math.abs(hoverPct - playedPct)}%"
				></div>
			{/if}
			<div
				class="absolute inset-y-0 left-0 rounded-full bg-accent"
				style="width: {playedPct}%"
			></div>
		{:else}
			<div
				class="absolute inset-y-0 left-0 rounded-full bg-white/80"
				style="width: {playedPct}%"
			></div>
		{/if}
		<div
			class="pointer-events-none absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow-[0_1px_4px_rgba(0,0,0,0.5)] transition-transform duration-(--dur-2) {dragging
				? 'scale-125'
				: 'group-hover:scale-110'}"
			style="left: {playedPct}%"
		></div>
	</div>

	{#if isProgress && formatTime && previewPct !== null && previewTime !== null}
		<div
			class="tnum player-chrome pointer-events-none absolute bottom-full z-10 mb-1 -translate-x-1/2 rounded-full bg-[var(--player-chrome)] px-2 py-0.5 text-[11px] font-semibold text-white"
			style="left: clamp(1.75rem, calc(0.375rem + (100% - 0.75rem) * {previewPct /
				100}), calc(100% - 1.75rem))"
		>
			{formatTime(previewTime)}
		</div>
	{/if}
</div>
