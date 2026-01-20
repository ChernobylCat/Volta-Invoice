/**
 * useWasmInvoice - React Hook for WASM-based Invoice PDF Generation
 *
 * This hook provides a robust interface for generating PDFs in the browser
 * using the VoltaInvoice WASM module.
 *
 * Features:
 * - Async WASM module loading with caching
 * - Debounced input to prevent render storms
 * - Automatic Blob URL cleanup on unmount
 * - Type-safe InvoiceData interface
 * - Comprehensive error handling
 *
 * @example
 * ```tsx
 * const { pdfUrl, isLoading, error, generatePdf } = useWasmInvoice();
 *
 * useEffect(() => {
 *   generatePdf(invoiceData);
 * }, [invoiceData]);
 *
 * return <iframe src={pdfUrl} />;
 * ```
 */

import { useState, useCallback, useRef, useEffect } from 'react';

// ============================================================================
// TYPE DEFINITIONS
// ============================================================================

/**
 * A single line item on the invoice.
 */
export interface LineItem {
    description: string;
    quantity: number;
    unit_price: number;
}

/**
 * Complete invoice data structure.
 * Must match the Rust `InvoiceData` struct exactly.
 */
export interface InvoiceData {
    // Invoice metadata
    invoice_number: string;
    issue_date: string;
    due_date: string;

    // Sender information
    from_name: string;
    from_address: string;
    from_email?: string;
    from_phone?: string;

    // Recipient information
    to_name: string;
    to_address: string;
    to_email?: string;

    // Line items
    items: LineItem[];

    // Additional fields
    notes?: string;
    currency?: string;
    tax_rate?: number;
    discount?: number;
}

/**
 * Error structure returned by the WASM module.
 */
export interface VoltaError {
    type: 'InvalidData' | 'PdfGeneration' | 'FontError' | 'SerializationError';
    message: string;
}

/**
 * WASM module interface.
 * This matches the exports from the compiled WASM package.
 */
interface VoltaWasmModule {
    generate_invoice_wasm: (data: InvoiceData) => Uint8Array;
    get_version: () => string;
}

/**
 * Return type for the useWasmInvoice hook.
 */
export interface UseWasmInvoiceResult {
    /** URL to the generated PDF blob, or null if not generated yet */
    pdfUrl: string | null;
    /** Whether the WASM module is loading or PDF is being generated */
    isLoading: boolean;
    /** Error message, or null if no error */
    error: string | null;
    /** Trigger PDF generation with new invoice data */
    generatePdf: (data: InvoiceData) => void;
    /** Whether the WASM module is ready */
    isReady: boolean;
    /** WASM module version */
    version: string | null;
}

// ============================================================================
// WASM LOADER
// ============================================================================

// Singleton promise for WASM module to prevent multiple loads
let wasmModulePromise: Promise<VoltaWasmModule> | null = null;

/**
 * Load the WASM module asynchronously.
 * Uses a singleton pattern to ensure the module is only loaded once.
 */
async function loadWasmModule(): Promise<VoltaWasmModule> {
    if (wasmModulePromise) {
        return wasmModulePromise;
    }

    wasmModulePromise = (async () => {
        try {
            // Dynamic import of the WASM package
            // In production, this path should match your wasm-pack output
            const wasmModule = await import('volta-core');

            // Initialize the WASM module if needed
            if (typeof wasmModule.default === 'function') {
                await wasmModule.default();
            }

            return wasmModule as unknown as VoltaWasmModule;
        } catch (error) {
            // Reset the promise so we can retry
            wasmModulePromise = null;
            throw error;
        }
    })();

    return wasmModulePromise;
}

// ============================================================================
// DEBOUNCE UTILITY
// ============================================================================

/**
 * Debounced function type with cancel method.
 */
type DebouncedFunction<T> = ((data: T) => void) & { cancel: () => void };

/**
 * Creates a debounced version of a function.
 * @param fn - The function to debounce
 * @param delay - Delay in milliseconds
 * @returns Debounced function with cancel method
 */
function createDebouncedInvoiceGenerator(
    fn: (data: InvoiceData) => void,
    delay: number
): DebouncedFunction<InvoiceData> {
    let timeoutId: ReturnType<typeof setTimeout> | null = null;

    const debouncedFn = ((data: InvoiceData) => {
        if (timeoutId) {
            clearTimeout(timeoutId);
        }
        timeoutId = setTimeout(() => {
            fn(data);
            timeoutId = null;
        }, delay);
    }) as DebouncedFunction<InvoiceData>;

    debouncedFn.cancel = () => {
        if (timeoutId) {
            clearTimeout(timeoutId);
            timeoutId = null;
        }
    };

    return debouncedFn;
}

// ============================================================================
// MAIN HOOK
// ============================================================================

/**
 * React hook for generating invoice PDFs using the VoltaInvoice WASM module.
 *
 * @param options - Configuration options
 * @param options.debounceMs - Debounce delay in milliseconds (default: 300)
 * @param options.autoLoad - Whether to auto-load the WASM module on mount (default: true)
 *
 * @returns Hook state and methods
 */
export function useWasmInvoice(options: {
    debounceMs?: number;
    autoLoad?: boolean;
} = {}): UseWasmInvoiceResult {
    const { debounceMs = 300, autoLoad = true } = options;

    // State
    const [pdfUrl, setPdfUrl] = useState<string | null>(null);
    const [isLoading, setIsLoading] = useState<boolean>(false);
    const [error, setError] = useState<string | null>(null);
    const [isReady, setIsReady] = useState<boolean>(false);
    const [version, setVersion] = useState<string | null>(null);

    // Refs for cleanup
    const wasmModuleRef = useRef<VoltaWasmModule | null>(null);
    const previousBlobUrlRef = useRef<string | null>(null);

    /**
     * Revoke the previous blob URL to prevent memory leaks.
     */
    const revokePreviousBlobUrl = useCallback(() => {
        if (previousBlobUrlRef.current) {
            URL.revokeObjectURL(previousBlobUrlRef.current);
            previousBlobUrlRef.current = null;
        }
    }, []);

    /**
     * Load the WASM module.
     */
    const loadModule = useCallback(async () => {
        if (wasmModuleRef.current) {
            return; // Already loaded
        }

        setIsLoading(true);
        setError(null);

        try {
            const module = await loadWasmModule();
            wasmModuleRef.current = module;
            setIsReady(true);

            // Get version
            try {
                setVersion(module.get_version());
            } catch {
                // Version function may not exist in some builds
            }
        } catch (err) {
            const message = err instanceof Error ? err.message : 'Failed to load WASM module';
            setError(message);
            console.error('[useWasmInvoice] Failed to load WASM module:', err);
        } finally {
            setIsLoading(false);
        }
    }, []);

    /**
     * Generate a PDF from invoice data.
     * This is the core function that calls the WASM module.
     */
    const generatePdfInternal = useCallback(async (data: InvoiceData) => {
        // Ensure module is loaded
        if (!wasmModuleRef.current) {
            await loadModule();
        }

        if (!wasmModuleRef.current) {
            setError('WASM module not available');
            return;
        }

        setIsLoading(true);
        setError(null);

        try {
            // Call WASM function
            const pdfBytes = wasmModuleRef.current.generate_invoice_wasm(data);

            // Create Blob from Uint8Array
            const blob = new Blob([pdfBytes], { type: 'application/pdf' });

            // Revoke previous URL to prevent memory leak
            revokePreviousBlobUrl();

            // Create new URL
            const url = URL.createObjectURL(blob);
            previousBlobUrlRef.current = url;
            setPdfUrl(url);
        } catch (err) {
            // Parse error from WASM (it returns JSON)
            let errorMessage: string;

            if (typeof err === 'string') {
                try {
                    const voltaError: VoltaError = JSON.parse(err);
                    errorMessage = `${voltaError.type}: ${voltaError.message}`;
                } catch {
                    errorMessage = err;
                }
            } else if (err instanceof Error) {
                errorMessage = err.message;
            } else {
                errorMessage = 'Unknown error during PDF generation';
            }

            setError(errorMessage);
            console.error('[useWasmInvoice] PDF generation failed:', err);
        } finally {
            setIsLoading(false);
        }
    }, [loadModule, revokePreviousBlobUrl]);

    /**
     * Debounced version of generatePdfInternal.
     * Created once and reused across renders.
     */
    const debouncedGeneratePdf = useRef<DebouncedFunction<InvoiceData>>(
        createDebouncedInvoiceGenerator((data: InvoiceData) => {
            generatePdfInternal(data);
        }, debounceMs)
    );

    // Update debounced function if debounceMs changes
    useEffect(() => {
        debouncedGeneratePdf.current = createDebouncedInvoiceGenerator((data: InvoiceData) => {
            generatePdfInternal(data);
        }, debounceMs);

        return () => {
            debouncedGeneratePdf.current.cancel();
        };
    }, [debounceMs, generatePdfInternal]);

    /**
     * Public API: trigger PDF generation.
     * This is debounced to prevent excessive WASM calls.
     */
    const generatePdf = useCallback((data: InvoiceData) => {
        debouncedGeneratePdf.current(data);
    }, []);

    // Auto-load WASM module on mount
    useEffect(() => {
        if (autoLoad) {
            loadModule();
        }

        // Cleanup on unmount
        return () => {
            revokePreviousBlobUrl();
            debouncedGeneratePdf.current.cancel();
        };
    }, [autoLoad, loadModule, revokePreviousBlobUrl]);

    return {
        pdfUrl,
        isLoading,
        error,
        generatePdf,
        isReady,
        version,
    };
}

// ============================================================================
// UTILITY EXPORTS
// ============================================================================

/**
 * Calculate invoice totals (mirrors Rust implementation).
 * Useful for displaying totals before PDF generation.
 */
export function calculateInvoiceTotals(data: InvoiceData): {
    subtotal: number;
    discountAmount: number;
    taxAmount: number;
    grandTotal: number;
} {
    const subtotal = data.items.reduce(
        (sum, item) => sum + item.quantity * item.unit_price,
        0
    );
    const discountAmount = data.discount ?? 0;
    const taxableAmount = subtotal - discountAmount;
    const taxAmount = taxableAmount * (data.tax_rate ?? 0) / 100;
    const grandTotal = subtotal - discountAmount + taxAmount;

    return {
        subtotal,
        discountAmount,
        taxAmount,
        grandTotal,
    };
}

/**
 * Validate invoice data client-side (mirrors Rust validation).
 * Returns null if valid, or an error message if invalid.
 */
export function validateInvoiceData(data: Partial<InvoiceData>): string | null {
    if (!data.invoice_number?.trim()) {
        return 'Invoice number is required';
    }
    if (!data.from_name?.trim()) {
        return 'Sender name is required';
    }
    if (!data.to_name?.trim()) {
        return 'Recipient name is required';
    }
    if (!data.items || data.items.length === 0) {
        return 'At least one line item is required';
    }

    for (let i = 0; i < data.items.length; i++) {
        const item = data.items[i];
        if (!item.description?.trim()) {
            return `Line item ${i + 1} has empty description`;
        }
        if (item.quantity <= 0) {
            return `Line item ${i + 1} has invalid quantity`;
        }
        if (item.unit_price < 0) {
            return `Line item ${i + 1} has negative unit price`;
        }
    }

    return null;
}

export default useWasmInvoice;
