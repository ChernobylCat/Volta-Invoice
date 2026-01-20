# Volta-Invoice

> **Invoice Generator SaaS** - Professional invoicing tool with Rust-based PDF engine.

---

**Volta-Invoice** (Glowing Perigee) is a high-performance invoice generation micro-SaaS. It combines a Go API gateway, a Next.js frontend, and a Rust core for blazing fast PDF rendering.

## 🏗 Architecture

- **Frontend**  : Next.js dashboard for managing invoices.
- **Backend**   : Go API handling requests and auth.
- **Core**      : Rust engine for PDF generation (WASM/Native).

## 🛠 Tech Stack

- **Frontend**  : Next.js, React
- **Backend**   : Go (Gin/Echo)
- **Engine**    : Rust (Printpdf / Lopdf)

## 🚀 Getting Started

```bash
# Frontend
cd frontend
npm install && npm run dev

# Backend
cd backend
go run .

# PDF Engine
cd volta-core
cargo build --release
```

## 📄 License
MIT
