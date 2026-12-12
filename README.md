# ZenFocus

A lightweight Windows desktop focus and screen-dimming utility built with **Tauri v2**, **React**, **TypeScript**, and **Rust**.

## Development

```bash
npm install
npm run verify
```

To run in development mode:

```bash
npx tauri dev
```

## Building

```bash
npm run build:app
```

This compiles the frontend and Rust backend into `ZenFocus.exe` alongside `WebView2Loader.dll`.
