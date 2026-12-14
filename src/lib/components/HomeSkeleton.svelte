<script lang="ts">
	let { label = '正在载入推荐' }: { label?: string } = $props();
</script>

<div class="animate-fade" aria-busy="true" aria-label={label}>
	<div
		class="relative mx-auto mb-9 flex min-h-[13rem] max-w-[74rem] flex-col justify-center overflow-hidden rounded-[20px] bg-elev/70 sm:min-h-[15rem] xl:h-[24rem]"
	>
		<div
			class="relative flex items-center gap-5 p-4 sm:gap-6 sm:p-6 lg:gap-8 lg:p-8 xl:h-full xl:p-0"
		>
			<div
				class="skeleton hidden aspect-2/3 w-[8rem] shrink-0 rounded-tile sm:block sm:w-[9rem] lg:w-[11rem] xl:h-full xl:w-auto xl:rounded-none"
			></div>
			<div class="min-w-0 flex-1 xl:py-8 xl:pr-8">
				<div class="skeleton h-8 w-[min(18rem,65%)] rounded-full sm:h-9 lg:h-10"></div>
				<div class="skeleton mt-2.5 h-[17px] w-[min(13rem,45%)] rounded-full"></div>
				<div class="skeleton mt-1.5 h-[15px] w-[min(20rem,72%)] rounded-full"></div>
				<div class="mt-4 flex gap-2">
					<div class="skeleton h-9 w-[7.25rem] rounded-control"></div>
					<div class="skeleton h-9 w-[5.5rem] rounded-control"></div>
				</div>
			</div>
		</div>
	</div>

	<div class="space-y-8">
		{#each ['a', 'b', 'c'] as row (row)}
			<section>
				<header class="mb-2 flex items-end justify-between">
					<div class="skeleton h-[1.375rem] w-[7rem] rounded-full"></div>
					<div class="skeleton h-3 w-8 rounded-full"></div>
				</header>
				<div
					class="flex gap-3 overflow-hidden [mask-image:linear-gradient(to_right,black_90%,transparent)] pl-6"
				>
					{#each Array.from({ length: 10 }, (_, i) => i) as index (index)}
						<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0">
							<div class="skeleton aspect-2/3 w-full rounded-tile"></div>
							<div class="skeleton mt-[7px] h-[13px] w-4/5 rounded-full"></div>
							<div class="skeleton mt-[5px] h-[11px] w-2/5 rounded-full"></div>
						</div>
					{/each}
				</div>
			</section>
		{/each}
	</div>
</div>
