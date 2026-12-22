import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    environment: 'node',
    include: ['runtime/**/*.test.ts', 'e2e/**/*.test.ts'],
    // Builds the packages the end-to-end tests read, once per run, with the built binary.
    globalSetup: ['e2e/setup.ts'],
  },
});
