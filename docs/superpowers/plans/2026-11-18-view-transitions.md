# View Transitions Implementation Plan (`API-167..169`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. 

**Goal:** Implement smooth page transitions in the SPA using the View Transitions API, ensuring a better UX without breaking the existing architecture.

**Architecture:**
1.  **Client-Side Integration:** Integrate the View Transitions API into the React Router setup.
2.  **Loco Compatibility:** Ensure the SPA shell (created in Wave 3) supports the transition markup.
3.  **Graceful Fallback:** Maintain functionality for browsers that do not support the View Transitions API.

**Tech Stack:**
- Loco 1.3.1 (Rust)
- React 19.3
- TypeScript 5.9

**Spec:**
- Finding 39 (Wave 5)
- API-167, API-168, API-169

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- No new Rust crates or npm packages.
- View transitions must not break existing navigation logic or SEO.

---

## 1. Verified baseline and scope

(Placeholder for baseline verification)

---

## 2. Implementation Tasks

- [ ] **Task 1: Add View Transitions support to the SPA router.**
- [ ] **Task 2: Implement graceful fallbacks.**
- [ ] **Task 3: Test and verify transition behavior.**
