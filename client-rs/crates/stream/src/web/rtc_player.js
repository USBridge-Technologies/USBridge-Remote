// The stream over WebRTC, in every browser and on pages without https, too.
// An open one answers to the same calls as one of wt_player.js.
(function () {
  'use strict';
  if (window.__usbridgeRTC) return;

  // The streamer's, which finds the way out of a home network with it.
  const ICE = [{ urls: 'stun:stun.l.google.com:19302' }];
  // Addresses of this network are there at once. Without the internet the
  // server above never answers, and the offer goes out with what there is.
  const GATHER_MS = 2000;
  const STATS_MS = 250;

  function codecs(kind) {
    const all = typeof RTCRtpReceiver === 'function' && RTCRtpReceiver.getCapabilities && RTCRtpReceiver.getCapabilities(kind);
    return all ? all.codecs : [];
  }

  function gathered(pc) {
    return new Promise((resolve) => {
      const look = () => { if (pc.iceGatheringState === 'complete') resolve(); };
      pc.addEventListener('icegatheringstatechange', look);
      setTimeout(resolve, GATHER_MS);
      look();
    });
  }

  // The codec that the answer has for the picture: the first it lists.
  function codecOf(sdp) {
    const video = sdp.split(/\r?\nm=/).find((part) => part.startsWith('video')) || '';
    const number = (/^video \S+ \S+ (\d+)/.exec(video) || [])[1];
    const name = (new RegExp('a=rtpmap:' + number + ' ([^/]+)/').exec(video) || [])[1] || '';
    return name.toUpperCase() === 'H265' ? 'h265' : 'h264';
  }

  // Browsers want a click before there is sound; the picture has none.
  function play(element) {
    Promise.resolve(element.play()).catch(() => {
      const again = () => { if (element.srcObject) element.play().catch(() => {}); };
      for (const name of ['pointerdown', 'keydown']) window.addEventListener(name, again, { once: true, capture: true });
    });
  }

  class Session {
    // opts: { hello: { codec }, videoEl, audioEl, onState(state, detail),
    //         offer(sdp): Promise of the answer }
    constructor(opts) {
      this._opts = opts;
      this.welcome = null;
      this._figures = { framesReceived: 0, framesDecoded: 0, framesDropped: 0, bytesReceived: 0, decodeTimeMs: 0, rttMs: 0, packetsReceived: 0, packetsLost: 0, jitterMs: 0 };
    }

    async open(timeoutMs) {
      const o = this._opts;
      const pc = this._pc = new RTCPeerConnection({ iceServers: ICE, bundlePolicy: 'max-bundle' });
      try {
        for (const kind of ['video', 'audio']) {
          const { receiver } = pc.addTransceiver(kind, { direction: 'recvonly' });
          // As soon as it is there, rather than evenly.
          if ('jitterBufferTarget' in receiver) receiver.jitterBufferTarget = 0;
          else if ('playoutDelayHint' in receiver) receiver.playoutDelayHint = 0;
        }
        pc.addEventListener('track', ({ track }) => {
          const element = track.kind === 'video' ? o.videoEl : o.audioEl;
          // Apart: together the picture would wait for the sound.
          element.srcObject = new MediaStream([track]);
          play(element);
        });
        o.videoEl.muted = o.videoEl.autoplay = o.videoEl.playsInline = true;
        this._input = pc.createDataChannel('input');

        await pc.setLocalDescription(await pc.createOffer());
        await gathered(pc);
        const sdp = await o.offer(pc.localDescription.sdp);
        this.welcome = { codec: codecOf(sdp) };
        await pc.setRemoteDescription({ type: 'answer', sdp });
        await this._connected(timeoutMs);
      } catch (error) {
        this.close();
        throw error;
      }
      pc.addEventListener('connectionstatechange', () => this._ended());
      this._timer = setInterval(() => this._count(), STATS_MS);
    }

    _connected(timeoutMs) {
      const pc = this._pc;
      return new Promise((resolve, reject) => {
        const look = () => {
          if (pc.connectionState === 'connected') resolve();
          else if (pc.connectionState === 'failed' || pc.connectionState === 'closed') reject(new Error('no way to the machine was found for WebRTC'));
        };
        pc.addEventListener('connectionstatechange', look);
        setTimeout(() => reject(new Error('WebRTC took too long to connect')), timeoutMs);
        look();
      });
    }

    // 'disconnected' can still pass.
    _ended() {
      const state = this._pc.connectionState;
      if (state !== 'failed' && state !== 'closed') return;
      this.close();
      this._opts.onState(state, 'WebRTC');
    }

    async _count() {
      if (this._counting) return;
      this._counting = true;
      try {
        const f = { ...this._figures };
        let chosen = false;
        (await this._pc.getStats()).forEach((r) => {
          if (r.type === 'inbound-rtp' && r.kind === 'video') {
            f.framesReceived = r.framesReceived || 0;
            f.framesDecoded = r.framesDecoded || 0;
            f.framesDropped = r.framesDropped || 0;
            f.bytesReceived = r.bytesReceived || 0;
            f.packetsReceived = r.packetsReceived || 0;
            f.packetsLost = Math.max(0, r.packetsLost || 0);
            f.jitterMs = (r.jitter || 0) * 1000;
            f.decodeTimeMs = (r.totalDecodeTime || 0) * 1000;
          } else if (r.type === 'candidate-pair' && typeof r.currentRoundTripTime === 'number' && !chosen) {
            f.rttMs = r.currentRoundTripTime * 1000;
            chosen = !!r.nominated;
          }
        });
        this._figures = f;
      } catch (_) { /* it has just been closed */ } finally {
        this._counting = false;
      }
    }

    getStats() { return this._figures; }

    sendInput(packet) {
      if (!this._input || this._input.readyState !== 'open') return false;
      this._input.send(packet);
      return true;
    }

    createDataChannel(label) {
      const channel = this._pc.createDataChannel(label);
      channel.binaryType = 'arraybuffer';
      return channel;
    }

    close() {
      clearInterval(this._timer);
      this._pc.close();
      this._opts.videoEl.srcObject = this._opts.audioEl.srcObject = null;
    }
  }

  window.__usbridgeRTC = {
    supported: () => typeof RTCPeerConnection === 'function',
    hevcSupported: async () => codecs('video').some((c) => c.mimeType.toLowerCase() === 'video/h265'),
    open: async (opts, timeoutMs) => {
      const session = new Session(opts);
      await session.open(timeoutMs);
      return session;
    },
  };
})();
