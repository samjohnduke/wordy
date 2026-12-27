import { defineConfig } from "vitest/config";

// The randomised merge tests take several seconds on a busy machine.
export default defineConfig({ test: { include: ["test/**/*.test.ts"], testTimeout: 60_000 } });
