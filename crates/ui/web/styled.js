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
    // Counts up to end the following of an earlier track.
    let following = 0;
    const stop = () => {
        following++;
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
        // Subtitles arrive as the server reads through the file, so they are
        // fetched again until it has them all.
        async follow(text, styled) {
            const mine = ++following;
            let pause = 1500, round = 0;
            while (mine === following) {
                await new Promise((r) => setTimeout(r, pause));
                // A drawing still starting has nothing to replace yet.
                if (mine !== following) return;
                if (styled && drawing && !ready) continue;
                let partial;
                try {
                    const reply = await fetch(text, { cache: 'no-store' });
                    if (!reply.ok) return;
                    partial = reply.headers.has('fenrir-partial');
                    await reply.arrayBuffer();
                } catch { return; }
                if (mine !== following) return;
                const again = `&round=${++round}`;
                if (styled && drawing) drawing.setTrackByUrl(styled + again);
                const track = document.querySelector('#player track');
                if (track) track.src = text + again;
                if (!partial) return;
                pause = Math.min(pause * 1.6, 15000);
            }
        },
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
