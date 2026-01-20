# Glowing Perigee - VoltaInvoice

> 🧾 **Invoice Generator SaaS** - A micro-SaaS invoice generation system with Rust PDF engine, Go API, and Next.js frontend.

## 📋 Overview

Glowing Perigee (VoltaInvoice) is a multi-service invoice generator featuring a Rust-based PDF rendering engine, Go backend API, and Next.js dashboard. Designed for high-performance PDF generation.

---

## 🛠️ Architecture

```
┌─────────────────┐     ┌─────────────────┐     ┌─────────────────┐
│   Next.js       │────▶│    Go API       │────▶│   Rust Core     │
│   Frontend      │     │    Gateway      │     │   PDF Engine    │
└─────────────────┘     └─────────────────┘     └─────────────────┘
```

### Components
| Service | Technology | Purpose |
|---------|------------|---------|
| `frontend/` | Next.js | Invoice dashboard |
| `backend/` | Go | API gateway |
| `volta-core/` | Rust | PDF generation |

---

## 📁 Project Structure

```
glowing-perigee/
├── frontend/         # Next.js dashboard
├── backend/          # Go API server
└── volta-core/       # Rust PDF engine
```

---

## 🚀 Getting Started

### Run All Services
```bash
# Backend
cd backend && go run .

# Frontend
cd frontend && npm run dev

# Rust Core (compile)
cd volta-core && cargo build --release
```

---

## 📄 License
MIT
