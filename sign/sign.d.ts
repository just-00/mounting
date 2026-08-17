export type InitInput =
  | RequestInfo
  | URL
  | Response
  | BufferSource
  | WebAssembly.Module;

export type SyncInitInput = BufferSource | WebAssembly.Module;

export interface InitOutput {
  readonly memory: WebAssembly.Memory;
  readonly decrypt_v1: (a: number, b: number, c: number) => void;
  readonly sign_v1: (a: number, b: number, c: number) => void;
}

export default function init(
  moduleOrPath?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>
): Promise<InitOutput>;

export function initSync(
  module?: { module: SyncInitInput } | SyncInitInput
): InitOutput;

export function sign_v1(input: string | null | undefined): string;

export function decrypt_v1(input: Uint8Array): void;
