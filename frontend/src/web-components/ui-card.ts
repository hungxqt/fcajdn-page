/**
 * <ui-card> custom element.
 * Open Shadow DOM with `<slot>` projection and zero inline `<style>` tags (CSP style-src 'self' safe).
 */
export class UiCardElement extends HTMLElement {
  static observedAttributes = ['variant', 'interactive'];

  constructor() {
    super();
    if (!this.shadowRoot) {
      const root = this.attachShadow({ mode: 'open' });
      const slot = document.createElement('slot');
      root.appendChild(slot);
    }
  }

  connectedCallback(): void {
    this.syncHostState();
  }

  attributeChangedCallback(_name: string, oldVal: string | null, newVal: string | null): void {
    if (oldVal !== newVal) {
      this.syncHostState();
    }
  }

  private syncHostState(): void {
    const variant = this.getAttribute('variant') ?? 'default';
    this.dataset.variant = variant;
    if (this.hasAttribute('interactive')) {
      this.dataset.interactive = 'true';
    } else {
      delete this.dataset.interactive;
    }
  }
}
