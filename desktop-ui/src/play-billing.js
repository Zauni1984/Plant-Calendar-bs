// Google Play Billing for the Android app (Trusted Web Activity).
//
// In the Play Store app the web app runs inside a TWA. Google Play policy
// requires Play Billing for digital subscriptions there, so Stripe checkout,
// invoices and the desktop licence purchase are hidden and subscriptions go
// through the Digital Goods API + Payment Request API instead:
//
//   getDigitalGoodsService('https://play.google.com/billing')
//     .getDetails(ids)      localized prices from Play
//     .listPurchases()      active purchases (restore after reinstall)
//   new PaymentRequest([{ supportedMethods: PLAY_METHOD, data: { sku } }])
//     .show()               Play purchase sheet → details.purchaseToken
//
// Every token goes to the backend (/play/verify), which checks it with
// Google, acknowledges it and applies the plan. Testing outside the Play
// Store needs chrome://flags/#enable-debug-for-store-billing.

export const PLAY_METHOD = 'https://play.google.com/billing';
export const PLAY_PACKAGE = 'com.sowling.app';

/** Play product ID per plan (must match the backend and the Play Console). */
export const PLAY_PRODUCTS = { basic: 'sowling_basic', pro: 'sowling_pro', nursery: 'sowling_nursery' };

const TWA_FLAG = 'pc_twa';

/**
 * Whether the page runs inside the Android app. The TWA opens the start URL
 * with an android-app:// referrer; later navigations lose it, so it is kept
 * for the session. `?source=twa` (start_url of the Android build) works too.
 */
export function isAndroidApp() {
  try {
    if (sessionStorage.getItem(TWA_FLAG) === '1') return true;
    const fromReferrer = document.referrer.startsWith(`android-app://${PLAY_PACKAGE}`);
    const fromQuery = new URLSearchParams(location.search).get('source') === 'twa';
    if (fromReferrer || fromQuery) {
      sessionStorage.setItem(TWA_FLAG, '1');
      return true;
    }
  } catch (_) { /* storage blocked */ }
  return false;
}

let servicePromise = null;

/** The Play Digital Goods service, or null when not available here. */
export function playService() {
  if (!servicePromise) {
    servicePromise = (async () => {
      if (typeof window.getDigitalGoodsService !== 'function') return null;
      try {
        return (await window.getDigitalGoodsService(PLAY_METHOD)) || null;
      } catch (_) {
        return null;
      }
    })();
  }
  return servicePromise;
}

/** { plan: { title, price } } with the localized Play price, or {}. */
export async function playPrices() {
  const service = await playService();
  if (!service) return {};
  try {
    const details = await service.getDetails(Object.values(PLAY_PRODUCTS));
    const out = {};
    for (const d of details || []) {
      const plan = Object.keys(PLAY_PRODUCTS).find((k) => PLAY_PRODUCTS[k] === d.itemId);
      if (!plan || !d.price) continue;
      let price = `${d.price.value} ${d.price.currency}`;
      try {
        price = new Intl.NumberFormat(undefined, { style: 'currency', currency: d.price.currency }).format(Number(d.price.value));
      } catch (_) { /* keep raw */ }
      out[plan] = { title: d.title, price, period: d.subscriptionPeriod || 'P1M' };
    }
    return out;
  } catch (_) {
    return {};
  }
}

/** Active Play purchases: [{ itemId, purchaseToken }]. */
export async function playPurchases() {
  const service = await playService();
  if (!service) return [];
  try {
    return (await service.listPurchases()) || [];
  } catch (_) {
    return [];
  }
}

/**
 * Open the Play purchase sheet. `current` = { itemId, purchaseToken } of a
 * running Play subscription for an upgrade/downgrade. `verify(token, id)`
 * must resolve after the backend accepted the purchase; the sheet then
 * closes with success. Resolves to verify's result, or null if cancelled.
 */
export async function purchasePlan(plan, { current = null, verify }) {
  const sku = PLAY_PRODUCTS[plan];
  if (!sku) throw new Error(`no Play product for ${plan}`);
  const data = { sku };
  if (current?.purchaseToken && current.itemId !== sku) {
    data.oldSku = current.itemId;
    data.purchaseToken = current.purchaseToken;
  }
  const request = new PaymentRequest(
    [{ supportedMethods: PLAY_METHOD, data }],
    // Required by the API, ignored by Play (the price comes from Play).
    { total: { label: 'Sowling', amount: { currency: 'EUR', value: '0' } } },
  );
  let response;
  try {
    response = await request.show();
  } catch (err) {
    if (err?.name === 'AbortError') return null;
    throw err;
  }
  const token = response?.details?.purchaseToken || response?.details?.token;
  if (!token) {
    await response.complete('fail').catch(() => {});
    throw new Error('no purchase token');
  }
  try {
    const result = await verify(token, sku);
    await response.complete('success').catch(() => {});
    return result;
  } catch (err) {
    await response.complete('fail').catch(() => {});
    throw err;
  }
}

/** Google Play's page to cancel or change a subscription. */
export function playManageUrl(productId) {
  const params = new URLSearchParams({ package: PLAY_PACKAGE });
  if (productId) params.set('sku', productId);
  return `https://play.google.com/store/account/subscriptions?${params}`;
}
