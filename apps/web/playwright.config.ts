import { defineConfig, devices } from "@playwright/test";

// 通常の `vite preview` (4173) を再利用しないよう、E2E 専用のポートを使う
const port = 4174;

export default defineConfig({
  testDir: "./e2e",
  timeout: 30_000,
  expect: { timeout: 10_000 },
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  // CI の再試行は、不安定なテストの特定に使う。再試行で成功しても、実行は失敗にする
  retries: process.env.CI ? 2 : 0,
  failOnFlakyTests: !!process.env.CI,
  reporter: process.env.CI ? [["github"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    colorScheme: "light",
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  webServer: {
    // 開発サーバーはページごとにモジュールを変換し直して遅いので、ビルド済み成果物を提供する。
    // Windows のコマンドプロンプトからも動くよう、`pnpm` を介さずに起動する
    command: `node scripts/tokens.mjs && npx vite build --mode e2e && npx vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}/robots.txt`,
    reuseExistingServer: !process.env.CI,
    timeout: 300_000,
  },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "firefox", use: { ...devices["Desktop Firefox"] } },
    { name: "webkit", use: { ...devices["Desktop Safari"] } },
    { name: "mobile-chromium", use: { ...devices["Pixel 7"] } },
    // iOS の Safari にだけ出る崩れを拾う
    { name: "mobile-webkit", use: { ...devices["iPhone 15"] } },
  ],
});
