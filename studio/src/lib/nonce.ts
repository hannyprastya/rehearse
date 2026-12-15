/** The nonce the page's content security policy lets styles in with, which Studio's server writes into the page. */
export const NONCE = document.querySelector<HTMLMetaElement>('meta[name="rehearse-nonce"]')?.content;
