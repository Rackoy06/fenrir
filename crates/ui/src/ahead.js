// Fetches and decodes a long show's pictures once the page is up, a few at a
// time, so that none has to be done while scrolling.
(async () => {
    const idle = () => new Promise((r) => (window.requestIdleCallback || setTimeout)(r));
    await new Promise((r) => setTimeout(r, 300));
    const images = [...document.querySelectorAll('.shelves img[loading="lazy"]')];
    for (let at = 0; at < images.length; at += 8) {
        // The viewer has gone somewhere else.
        if (!images[at].isConnected) return;
        await Promise.all(images.slice(at, at + 8).map((image) => {
            image.loading = 'eager';
            return image.decode().catch(() => {});
        }));
        await idle();
    }
})();
