// Draws styled (ASS) subtitles over the video with SubtitlesOctopus. Where it
// cannot, the plain text track shows instead: no WebAssembly, no way to make
// the page full screen (iPhone), or the video itself made full screen.
(() => {
    const plain = (video, mode) => { for (const t of video.textTracks) t.mode = mode; };
    let loading = null;
    const library = () => loading ||= new Promise((resolve, reject) => {
        const script = document.createElement('script');
        script.src = '/octopus/subtitles-octopus.js';
        script.onload = resolve;
        script.onerror = () => { loading = null; reject(); };
        document.head.appendChild(script);
    });
    let wanted = null, drawing = null, ready = false;
    const stop = () => {
        wanted = null;
        ready = false;
        try { drawing?.dispose(); } catch {}
        drawing = null;
    };
    // The text track shows until the drawing is ready, and whenever the video
    // alone is full screen, which leaves the drawing behind.
    const update = () => {
        const video = document.getElementById('player');
        if (!video || !wanted) return;
        const alone = document.fullscreenElement === video || video.webkitDisplayingFullscreen;
        plain(video, ready && !alone ? 'hidden' : 'showing');
    };
    for (const event of ['fullscreenchange', 'webkitbeginfullscreen', 'webkitendfullscreen']) {
        document.addEventListener(event, () => setTimeout(update), true);
    }
    window.fenrirStyled = {
        stop,
        async start(url, fonts, offset) {
            stop();
            const video = document.getElementById('player');
            if (!video) return;
            if (!window.WebAssembly || !document.fullscreenEnabled) return plain(video, 'showing');
            wanted = url;
            update();
            try {
                await library();
                // It sizes itself from the picture, which has to be known first.
                if (!video.videoWidth) {
                    await new Promise((ready) => video.addEventListener('loadeddata', ready, { once: true }));
                }
                if (wanted !== url || !video.isConnected) return;
                drawing = new window.SubtitlesOctopus({
                    video,
                    subUrl: url,
                    fonts,
                    timeOffset: offset,
                    workerUrl: '/octopus/subtitles-octopus-worker.js',
                    fallbackFont: '/octopus/default.woff2',
                    onReady: () => { if (wanted === url) { ready = true; update(); } },
                    onError: () => { stop(); plain(video, 'showing'); },
                });
                // Its own delayed resize can run after it has been put away,
                // and would then complain that there is nothing to size.
                const instance = drawing, resize = instance.resize;
                instance.resize = (...size) => { if (instance.video) resize(...size); };
            } catch {
                plain(video, 'showing');
            }
        },
    };
})();
