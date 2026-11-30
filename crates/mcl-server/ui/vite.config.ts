import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// base "./": /admin/ 이든 /mcl/admin/ 이든 상대 경로로 동작하도록.
// 개발 중에는 로컬 mcl-server(MCL_ADMIN_NO_AUTH=1)로 API를 넘긴다.
export default defineConfig({
  base: "./",
  plugins: [react()],
  server: { proxy: { "/api": { target: "http://127.0.0.1:8080/admin", changeOrigin: true } } },
});
