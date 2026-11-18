# Live Interactive Reaction Streams Implementation Plan (`API-177..179`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. 

**Goal:** Implement a system for live interactive reactions on entities within the application, allowing users to send reactions (e.g., like, clap, heart) and see them reflected in real-time.

**Architecture:**
1.  **Database Model:** Create a `Reaction` model to store reactions, linked to a user and an entity (e.g., event, post).
2.  **Migration:** Create a `reactions` table with appropriate indexes.
3.  **Controller:** Implement `ReactionsController` with endpoints:
    -   `POST /api/reactions`: To submit a reaction.
    -   `GET /api/reactions/:entity_id`: To fetch reactions for a specific entity.
4.  **Real-Time & Accessibility:** 
    -   Use efficient real-time updates (e.g., Server-Sent Events if supported, or throttled polling as a fallback) to ensure performance.
    -   Implement `aria-live="polite"` for reaction updates to ensure accessibility for screen reader users, while ensuring high-frequency updates do not disrupt navigation.

**Tech Stack:**
- Loco 1.3.1 (Rust)
- SQLite/PostgreSQL (as configured in `config/`)
- TypeScript (client-side)

**Spec:**
- Finding 42
- API-177 (POST reaction), API-178 (GET reactions), API-179 (Reaction model/migration)

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- No new Rust crates or npm packages.
- Ensure performant queries for reaction retrieval.
- Handle user authentication for submitting reactions.

---

## 1. Verified baseline and scope

(Placeholder for baseline verification)

---

## 2. Implementation Tasks

- [ ] **Task 1: Manually define `Reaction` model.**
- [ ] **Task 2: Create database migration for `reactions` table.**
- [ ] **Task 3: Implement `ReactionsController` with `create` and `list` endpoints.**
- [ ] **Task 4: Add client-side reaction interaction with accessibility (`aria-live`) and performance optimizations.**
- [ ] **Task 5: Test and verify reaction flow.**
