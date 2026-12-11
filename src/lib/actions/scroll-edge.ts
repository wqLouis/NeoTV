export interface ScrollEdgeOptions {
	axis?: 'x' | 'y';
	/** Called whenever the at-start / at-end state changes. */
	onchange?: (state: { start: boolean; end: boolean }) => void;
}

/**
 * Tracks whether a scroll container has content beyond its start or end.
 * Components use it to show the scroll-edge fade only on the side that has
 * more content, mirroring the platform's scroll edge effect.
 */
export function scrollEdge(node: HTMLElement, options: ScrollEdgeOptions = {}) {
	const axis = options.axis ?? 'y';
	let last = { start: false, end: false };

	function measure() {
		const position = axis === 'y' ? node.scrollTop : node.scrollLeft;
		const extent =
			axis === 'y' ? node.scrollHeight - node.clientHeight : node.scrollWidth - node.clientWidth;
		const next = {
			start: position > 2,
			end: extent > 2 && position < extent - 2
		};
		if (next.start === last.start && next.end === last.end) return;
		last = next;
		node.dataset.edgeStart = String(next.start);
		node.dataset.edgeEnd = String(next.end);
		options.onchange?.(next);
	}

	const frame = requestAnimationFrame(measure);
	const observer = new ResizeObserver(measure);
	observer.observe(node);
	const mutations = new MutationObserver(measure);
	mutations.observe(node, { childList: true, subtree: true, characterData: true });
	node.addEventListener('scroll', measure, { passive: true });

	return {
		destroy() {
			cancelAnimationFrame(frame);
			observer.disconnect();
			mutations.disconnect();
			node.removeEventListener('scroll', measure);
		}
	};
}
