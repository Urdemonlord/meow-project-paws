import { defineConfig } from "vite";
import react from "@vitejs/plugin-react-swc";
import path from "path";
import { componentTagger } from "lovable-tagger";

// https://vitejs.dev/config/
export default defineConfig(({ mode }) => ({
  server: {
    host: "::",
    port: 8080,
  },
  plugins: [react(), mode === "development" && componentTagger()].filter(Boolean),
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
      "@dnd-kit/core": path.resolve(__dirname, "./src/lib/dnd-kit/core"),
      "@dnd-kit/sortable": path.resolve(__dirname, "./src/lib/dnd-kit/sortable"),
      "@dnd-kit/utilities": path.resolve(__dirname, "./src/lib/dnd-kit/utilities"),
    },
  },
}));
