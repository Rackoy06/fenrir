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
    let wanted = null, drawing = null;
    const stop = () => {
        wanted = null;
        try { drawing?.dispose(); } catch {}
        drawing = null;
    };
    // The video alone going full screen leaves the drawing behind, so the text
    // track takes over. Safari says so in its own way.
    const follow = (video, alone) => { if (video && drawing) plain(video, alone ? 'showing' : 'hidden'); };
    document.addEventListener('fullscreenchange', () => {
        const video = document.getElementById('player');
        follow(video, document.fullscreenElement === video);
    });
    for (const [event, alone] of [['webkitbeginfullscreen', true], ['webkitendfullscreen', false]]) {
        document.addEventListener(event, (e) => follow(e.target, alone), true);
    }
    window.fenrirStyled = {
        stop,
        async start(url, fonts, offset) {
            stop();
            const video = document.getElementById('player');
            if (!video) return;
            if (!window.WebAssembly || !document.fullscreenEnabled) return plain(video, 'showing');
            wanted = url;
            // Plain text shows until the styled drawing is ready.
            plain(video, 'showing');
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
                    onReady: () => { if (wanted === url && document.fullscreenElement !== video) plain(video, 'hidden'); },
                    onError: () => { stop(); plain(video, 'showing'); },
                });
            } catch {
                plain(video, 'showing');
            }
        },
    };
})();
