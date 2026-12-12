/**
 * Deadline for a request that crosses the Tauri IPC boundary.
 *
 * A webview `invoke` settles only when the Rust side answers. If that answer
 * never comes — a command that panicked, a future the runtime dropped — the
 * `await` simply never returns, and the screen keeps its skeletons forever with
 * nothing to retry. Every call therefore races a deadline, turning a silent
 * backend into the ordinary error state the UI already knows how to show.
 */
export class DeadlineError extends Error {
	constructor(ms: number) {
		super(`请求超时（${Math.round(ms / 1000)} 秒无响应）`);
		this.name = 'DeadlineError';
	}
}

export function withDeadline<T>(promise: Promise<T>, ms: number): Promise<T> {
	return new Promise<T>((resolve, reject) => {
		const timer = setTimeout(() => reject(new DeadlineError(ms)), ms);
		promise.then(
			(value) => {
				clearTimeout(timer);
				resolve(value);
			},
			(error: unknown) => {
				clearTimeout(timer);
				reject(error);
			}
		);
	});
}
