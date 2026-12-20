import { defineConfig} from 'vite'
import react from '@vitejs/plugin-react-swc'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react()],
  build: {
    rollupOptions: {
      output: {
        manualChunks: function (id) {
          if (id.includes("node_modules")) {
            if (id.includes("pdf")) return "pdf";
            if (id.includes("react")) return "react";
            return "vendor";
          }
        },
      },
    },
  },
  server: {
	open: true,
	port: 3001,
    proxy: {
      "/ui/api": {
		target: "http://localhost:3000",
		changeOrigin: true
	  }
    },
  },
});
