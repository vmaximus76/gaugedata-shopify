import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  build: {
    rollupOptions: {
      output: {
        // Force the output to be a single, predictable file name
        entryFileNames: `gaugedata-client.js`,
        chunkFileNames: `gaugedata-client.js`,
        assetFileNames: `gaugedata-styles.[ext]`
      }
    }
  }
})