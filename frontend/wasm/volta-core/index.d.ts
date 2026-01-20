// Type definitions for the volta-core WASM module
// This file should be placed in frontend/wasm/volta-core/index.d.ts

declare module 'volta-core' {
    /**
     * Generate an invoice PDF from the provided data.
     * @param data Invoice data object
     * @returns Uint8Array containing PDF bytes
     * @throws Error with JSON message on failure
     */
    export function generate_invoice_wasm(data: unknown): Uint8Array;

    /**
     * Get the version of the WASM module.
     * @returns Version string
     */
    export function get_version(): string;

    /**
     * Initialize the WASM module (called automatically).
     */
    export default function init(): Promise<void>;
}
