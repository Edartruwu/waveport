// @ts-check
/**
 * A transport for Pipecat's JavaScript client over a Waveport daemon's
 * own signalling.
 *
 * ```js
 * import { PipecatClient } from "@pipecat-ai/client-js";
 * import { WaveportTransport } from "@waveport/pipecat-transport";
 *
 * const client = new PipecatClient({ transport: new WaveportTransport(), enableMic: true });
 * // The page's server makes the session and answers `{ url, token }`.
 * await client.startBotAndConnect({ endpoint: "/session" });
 * ```
 *
 * An application written for Pipecat's client can call a daemon with
 * the transport it has (`SmallWebRTCTransport`): the daemon answers
 * what that transport asks and speaks RTVI on its call. This transport
 * is for an application that wants what that way does not have. The
 * client here is `@waveport/client`, on the daemon's own protocol, and
 * RTVI is spoken in the page (`gateway.js`):
 *
 * - **A call that comes back.** A line that drops leaves the session
 *   waiting, and the client comes back to it by itself, on a new call,
 *   and is told what it missed and nothing twice.
 * - **Another way where no call gets through.** Where neither
 *   datagrams nor a connection reach the daemon, the call is made over
 *   a WebSocket, with the same token.
 * - **What was played is said as it is played.** The session is told
 *   where the browser is in what it plays, so what an agent takes for
 *   heard when it is interrupted is what was heard.
 *
 * What the agent says is given to the application to play, as
 * Pipecat's transports give it: a track (`onTrackStarted`,
 * `tracks().bot.audio`).
 *
 * @module
 */

import { DeviceError, RTVIMessage, Transport, UnsupportedFeatureError } from "@pipecat-ai/client-js";
import { call, microphone } from "@waveport/client";

import { Gateway } from "./gateway.js";

export { Gateway, LABEL, PEER_LEFT, VERSION as RTVI } from "./gateway.js";

/** The version of this package, which `bot-ready` says. */
export const VERSION = "0.1.0";

/** Who answers `client-ready`: the mapping is done here. */
const ABOUT = Object.freeze({ library: "@waveport/pipecat-transport", library_version: VERSION });

/** What a client of Pipecat's is told of, and so what the session is asked to tell. */
const FEATURES = Object.freeze(["said", "hearing", "tools"]);

/** The application's end of the call, as a participant. */
const LOCAL = Object.freeze({ id: "local", name: "local", local: true });

/**
 * @typedef {import("@waveport/client").Client} Client
 * @typedef {import("@waveport/client").Voice} Voice
 * @typedef {import("@waveport/client").CallVoice} CallVoice
 * @typedef {import("@waveport/client").protocol.Resume} Resume
 * @typedef {import("@pipecat-ai/client-js").TransportState} TransportState
 * @typedef {import("@pipecat-ai/client-js").Participant} Participant
 * @typedef {Parameters<typeof call>[1]} CallOptions
 */

/**
 * What the transport is made with.
 *
 * @typedef {object} Options
 * @property {string | URL} [url] Where the daemon is, where what a
 *   client connects with does not say.
 * @property {"webrtc" | "websocket"} [over] What the call is made
 *   over. Left out, it is made over WebRTC where a call gets through to
 *   the daemon, and over a WebSocket otherwise.
 * @property {boolean} [keepsSession] Whether the session goes on when
 *   the client disconnects, to be come back to with `resume`. Left
 *   out, a client that disconnects ends its session.
 * @property {MediaTrackConstraints} [constraints] What is asked of the
 *   microphone, beyond one channel with the echo, the noise and the
 *   level seen to.
 * @property {string | URL} [worklet] Where `worklet.js` of
 *   `@waveport/client` is served, which a call over a WebSocket plays
 *   and hears with. Left out, it is asked for beside the script the
 *   client is in, which is where a bundler has to have put it.
 * @property {Omit<NonNullable<CallOptions>, "voice" | "token" | "over" | "resume" | "features">} [client]
 *   What the client of the session is made with: how long it tries to
 *   come back (`patienceMs`), how long a call may take (`callWithinMs`).
 * @property {typeof call} [call] What makes the call, in place of
 *   `call` of `@waveport/client`.
 */

/**
 * What a client connects with: what `PipecatClient.connect` is given,
 * or what the address that `startBotAndConnect` posts to answers. The
 * daemon's own `POST /v1/sessions` answers `client_token`.
 *
 * @typedef {object} ConnectionParams
 * @property {string | URL} [url] Where the daemon is. Left out, it is
 *   what the transport was made with, or where the session was started.
 * @property {string} [token] The client token of the session.
 * @property {string} [client_token] The same.
 * @property {Resume} [resume] Where a client was that comes back to a
 *   session it left (`transport.resume`), in place of a token.
 */

/** @param {unknown} value @returns {value is Record<string, unknown>} */
const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);

/**
 * What kind of failure a browser means that gives no microphone.
 *
 * @param {unknown} error
 * @returns {import("@pipecat-ai/client-js").DeviceErrorType}
 */
function kindOf(error) {
  switch (error instanceof Error ? error.name : "") {
    case "NotAllowedError":
    case "SecurityError":
      return "permissions";
    case "NotFoundError":
      return "not-found";
    case "OverconstrainedError":
      return "constraints";
    case "NotReadableError":
    case "AbortError":
      return "in-use";
    default:
      return "unknown";
  }
}

/**
 * What stands in for the element that plays a call: the application
 * plays it, and this tells it of each call's track and keeps the track
 * unheard when the voice says so.
 */
class Plays {
  autoplay = true;

  /** @type {MediaStream | null} */
  #stream = null;

  #muted = false;

  /** @type {(track: MediaStreamTrack | undefined) => void} */
  #tells;

  /** @param {(track: MediaStreamTrack | undefined) => void} tells */
  constructor(tells) {
    this.#tells = tells;
  }

  get muted() {
    return this.#muted;
  }

  set muted(muted) {
    this.#muted = muted;
    const track = this.#stream?.getAudioTracks()[0];
    if (track !== undefined) {
      track.enabled = !muted;
    }
  }

  /** @returns {MediaProvider | null} */
  get srcObject() {
    return this.#stream;
  }

  /** @param {MediaProvider | null} stream */
  set srcObject(stream) {
    // A page gives an element other things to play than a stream. A
    // voice gives this one a stream, or nothing.
    this.#stream = stream instanceof MediaStream ? stream : null;
    const track = this.#stream?.getAudioTracks()[0];
    if (track !== undefined) {
      track.enabled = !this.#muted;
    }
    this.#tells(track);
  }

  // The application plays.
  async play() {}
}

/**
 * A transport for Pipecat's client over a Waveport daemon's own
 * signalling.
 *
 * What it keeps is in fields that are not private, as the fields of
 * the class it extends are: Pipecat's client hands an application its
 * transport behind a proxy, and what is private cannot be read through
 * one.
 */
export class WaveportTransport extends Transport {
  /** @type {Options} */
  _made;

  /** @type {Gateway | undefined} */
  _gateway;

  /** @type {Client | undefined} */
  _client;

  /** @type {Voice | CallVoice | undefined} */
  _voice;

  /** What the browser gave for a microphone. @type {MediaStream | undefined} */
  _microphone;

  /** Whether the microphone is to be heard. */
  _enabled = true;

  /** The track of what the agent says, as the application was told of it. @type {MediaStreamTrack | undefined} */
  _heard;

  /** Whether the application is told of that track as it changes. */
  _tellsOfTracks = false;

  /** The track of the microphone, where the application was told that it is heard. @type {MediaStreamTrack | undefined} */
  _mine;

  /**
   * How many calls the transport has let go of. What was begun for one
   * call, while its user was asked or while it was made, is not
   * finished for another.
   */
  _era = 0;

  /** The asking of the browser for a microphone, while it is asked, and for which call. @type {{ era: number, done: Promise<void> } | undefined} */
  _opening;

  /** The microphone the application chose, for the calls to come too. @type {string | undefined} */
  _chosen;

  /** The making of a call, while it is made. @type {Promise<void> | undefined} */
  _calling;

  /** @type {MediaDeviceInfo | undefined} */
  _mic;

  /** @type {MediaDeviceInfo | undefined} */
  _speaker;

  /** What ends the listening to the client. @type {(() => void)[]} */
  _listening = [];

  /** Where the client was when it was let go of. @type {Resume | undefined} */
  _resume;

  /** @param {Options} [options] */
  constructor(options = {}) {
    super();
    this._made = options;
  }

  /**
   * @override
   * @param {import("@pipecat-ai/client-js").PipecatClientOptions} options
   * @param {(message: RTVIMessage) => void} messageHandler
   */
  initialize(options, messageHandler) {
    this._options = options;
    this._callbacks = options.callbacks ?? {};
    this._onMessage = messageHandler;
    this._enabled = options.enableMic !== false;
  }

  /**
   * Asks the browser for the microphone, where the application wants
   * one, and tells it what devices there are. A browser that gives
   * none is told of (`onDeviceError`) and is no failure: the call
   * listens, and `enableMic(true)` asks again.
   *
   * @override
   */
  async initDevices() {
    const idle = this.state === "disconnected" || this.state === "initialized";
    if (idle) {
      this.state = "initializing";
    }
    if (this._enabled && !this._hasMicrophone()) {
      await this._opens();
    }
    await this._lists();
    // Unless something else became of the transport while the browser
    // was asked.
    if (idle && this.state === "initializing") {
      this.state = "initialized";
    }
  }

  /**
   * @override
   * @param {unknown} [connectParams]
   * @returns {{ url: string, token?: string, resume?: Resume }}
   */
  _validateConnectionParams(connectParams) {
    const given = isObject(connectParams) ? connectParams : {};
    const token = given.token ?? given.client_token;
    const { resume } = given;
    if (token !== undefined && typeof token !== "string") {
      throw new Error("`token` is not text");
    }
    if (resume !== undefined && !isObject(resume)) {
      throw new Error("`resume` is not what `transport.resume` gives");
    }
    if (token === undefined && resume === undefined) {
      throw new Error("neither `token` nor `resume` says which session");
    }
    const where = given.url ?? this._made.url ?? this._startedAt();
    if (typeof where !== "string" && !(where instanceof URL)) {
      throw new Error("nothing says where the daemon is: `url`");
    }
    const url = new URL(where, globalThis.location?.href);
    if (!["http:", "https:", "ws:", "wss:"].includes(url.protocol)) {
      throw new Error("`url` is no address of a daemon");
    }
    /** @type {{ url: string, token?: string, resume?: Resume }} */
    const params = { url: url.href };
    if (resume !== undefined) {
      params.resume = /** @type {Resume} */ (/** @type {unknown} */ (resume));
    } else if (token !== undefined) {
      params.token = token;
    }
    return params;
  }

  /**
   * Where the session was started, if the client started it: a daemon
   * that makes a session is where the session is.
   *
   * @returns {string | undefined}
   */
  _startedAt() {
    const endpoint = this._startBotParams?.endpoint;
    if (endpoint === undefined) {
      return undefined;
    }
    const asked = typeof endpoint === "string" || endpoint instanceof URL ? endpoint : endpoint.url;
    try {
      return new URL(asked, globalThis.location?.href).origin;
    } catch {
      return undefined;
    }
  }

  /**
   * @override
   * @param {unknown} [connectParams]
   */
  async _connect(connectParams) {
    // What is done with the microphone while the call is made waits
    // for it where it needs the call: another microphone, and the
    // first one of a client that listened.
    let made = () => {};
    /** @type {Promise<void>} */
    const calling = new Promise((resolve) => {
      made = () => resolve(undefined);
    });
    this._calling = calling;
    try {
      await this._calls(connectParams);
    } finally {
      // A client that was let go of and connected again meanwhile is
      // making a call of its own.
      if (this._calling === calling) {
        this._calling = undefined;
      }
      made();
    }
  }

  /**
   * Makes the call a client connects with.
   *
   * @param {unknown} connectParams
   */
  async _calls(connectParams) {
    const { url, token, resume } = /** @type {{ url: string, token?: string, resume?: Resume }} */ (connectParams);
    // A client that is let go of and connects again has another
    // signal by then: this call is let go of by the one it began with.
    const signal = this._abortController?.signal;
    const aborted = () => signal?.aborted === true;
    this.state = "connecting";
    // A client that connects again has let go of its microphone since.
    if (this._enabled && !this._hasMicrophone()) {
      await this._opens();
      if (aborted()) {
        // It was let go of while the browser was asked, which takes as
        // long as its user takes to answer, and no call is made for it.
        // What the browser gave too late was let go of as it came.
        return;
      }
    }
    const gateway = new Gateway({ about: ABOUT });
    const plays = new Plays((track) => this._hears(track));
    const calls = this._made.call ?? call;
    /** @type {Awaited<ReturnType<typeof call>>} */
    let made;
    try {
      made = await calls(url, {
        ...this._made.client,
        ...(resume === undefined ? { token } : { resume }),
        ...(this._made.over === undefined ? {} : { over: this._made.over }),
        features: [...FEATURES],
        voice: {
          // The microphone is the transport's to let go of, and what
          // the agent says is the application's to play.
          microphone: this._microphone ?? null,
          owned: false,
          element: plays,
          output: "stream",
          ...(this._made.worklet === undefined ? {} : { worklet: this._made.worklet }),
        },
      });
    } catch (error) {
      this.state = "error";
      throw error;
    }
    const { client, voice } = made;
    if (aborted()) {
      // It was let go of while it connected.
      this._lets(client, voice);
      return;
    }
    this._gateway = gateway;
    this._client = client;
    this._voice = voice;
    this._resume = undefined;
    if (voice !== undefined) {
      // A voice is not muted until it is told so, and mutes whatever
      // it is given to hear with from then on: one that is not to be
      // heard is told before it is given anything else.
      voice.muted = !this._enabled;
    }
    // The client was welcomed before anybody could listen to it.
    this._tells(gateway.told(client.welcome));
    this._listening = [
      client.on("message", (message) => this._tells(gateway.told(message))),
      client.on("closed", (end) => this._closed(end)),
    ];
    // What plays a call over a WebSocket is one stream for all of it.
    if (voice !== undefined && "output" in voice) {
      this._heard = voice.output?.getAudioTracks()[0];
    }
    this.state = "connected";
    this._callbacks.onConnected?.();
    this._callbacks.onBotConnected?.(this._bot());
    this._tellsOfTracks = true;
    this._says(this._enabled ? this._track() : undefined);
    if (this._heard !== undefined) {
      this._callbacks.onTrackStarted?.(this._heard, this._bot());
    }
  }

  /**
   * @override
   */
  sendReadyMessage() {
    // A client that was let go of while it connected is ready for
    // nothing.
    if (this._client === undefined) {
      return;
    }
    this.state = "ready";
    this.sendMessage(RTVIMessage.clientReady());
  }

  /**
   * Takes what the client of Pipecat's says. What it means to the
   * session is said to it at once. What answers it comes after this
   * has returned, as an answer from a server does.
   *
   * @override
   * @param {RTVIMessage} message
   */
  sendMessage(message) {
    const gateway = this._gateway;
    const client = this._client;
    if (gateway === undefined || client === undefined) {
      // There is nobody to say it to, as on a call that is not there.
      return;
    }
    const { means, answers } = gateway.heard(message);
    if (means !== undefined) {
      try {
        switch (means.type) {
          case "text":
            client.text(means.text);
            break;
          case "dtmf":
            client.dtmf(means.keys);
            break;
          default:
            client.bye();
            break;
        }
      } catch (error) {
        // It did not reach the session: no turn comes of it, and the
        // client is told why by the id of its message.
        gateway.forget(message.id);
        const why = error instanceof Error ? error.message : "it could not be said to the session";
        answers.push({ label: "rtvi-ai", type: "error-response", id: message.id, data: { error: why } });
      }
    }
    if (answers.length > 0) {
      queueMicrotask(() => this._tells(answers));
    }
  }

  /**
   * @override
   */
  async _disconnect() {
    const client = this._client;
    const voice = this._voice;
    if (client === undefined && this.state === "disconnected") {
      // There is nothing to let go of.
      return;
    }
    this._era += 1;
    this.state = "disconnecting";
    this._tellsOfTracks = false;
    for (const stop of this._listening.splice(0)) {
      stop();
    }
    this._gateway = undefined;
    this._client = undefined;
    this._voice = undefined;
    // What was played is over with the call, and the application is
    // told so once.
    const heard = this._heard;
    this._heard = undefined;
    if (client !== undefined) {
      this._lets(client, voice);
    }
    if (heard !== undefined) {
      this._callbacks.onTrackStopped?.(heard, this._bot(client));
    }
    // The microphone is let go of with the call: a client that
    // connects again asks for it again.
    this._releases();
    if (client !== undefined) {
      this._callbacks.onDisconnected?.();
    }
    this.state = "disconnected";
  }

  /**
   * Lets go of a client and its voice: the session ends, or goes on
   * where the transport was made to keep it.
   *
   * @param {Client} client
   * @param {Voice | CallVoice | undefined} voice
   */
  _lets(client, voice) {
    // One that has no part in its session any more is neither said
    // goodbye for nor come back to.
    if (client.status !== "closed") {
      if (this._made.keepsSession === true) {
        this._resume = client.resume;
        client.detach();
      } else {
        client.bye();
      }
    }
    voice?.stop();
  }

  /**
   * Tells the client of Pipecat's what a gateway says. What is not
   * RTVI in it is the word of Pipecat's own transport that a peer has
   * left: here the client of the session says when it is over.
   *
   * @param {import("./gateway.js").Says[]} said
   */
  _tells(said) {
    for (const one of said) {
      if ("label" in one) {
        this._onMessage(/** @type {RTVIMessage} */ (one));
      }
    }
  }

  /**
   * The client has no part in its session any more, and it was not
   * the transport that let go of it: the transport stops listening to
   * a client before it does.
   *
   * @param {{ reason: string, error?: Error }} end
   */
  _closed(end) {
    if (end.reason === "left") {
      // Whoever has the client of the session let go of its line
      // (`transport.client.detach()`). The session goes on, so no bot
      // left, and the call is over here as for a client that
      // disconnects.
      void this._disconnect();
      return;
    }
    if (end.reason === "ended") {
      // The session is over: its agent has left.
      this._callbacks.onBotDisconnected?.(this._bot());
      return;
    }
    // Nobody said the session was over, so the client is not told that
    // its bot left: the line was lost and not had back, the session
    // did not take its client back, or another client came in the
    // place of this one. It is told of an error that ends its call,
    // and disconnects for it.
    /** @type {Record<string, string>} */
    const why = {
      gone: "the line to the session was lost, and could not be had back in the time the session waits",
      refused: `the session did not take its client back: ${end.error?.message ?? "it was refused"}`,
      replaced: "another client came to the session in the place of this one",
    };
    const error = why[end.reason] ?? "the client has no part in its session any more";
    this.state = "error";
    this._tells([{ label: "rtvi-ai", type: "error", data: { error, fatal: true } }]);
  }

  /**
   * The agent's end of the call, as a participant.
   *
   * @param {Client | undefined} [client]
   * @returns {Participant}
   */
  _bot(client = this._client) {
    return { id: client?.session ?? "bot", name: "bot", local: false };
  }

  /**
   * What a call gives to be played: the track of the call the client
   * is on, which is another when it comes back, or none between two.
   *
   * @param {MediaStreamTrack | undefined} track
   */
  _hears(track) {
    const before = this._heard;
    if (before === track) {
      return;
    }
    this._heard = track;
    if (!this._tellsOfTracks) {
      return;
    }
    if (before !== undefined) {
      this._callbacks.onTrackStopped?.(before, this._bot());
    }
    if (track !== undefined) {
      this._callbacks.onTrackStarted?.(track, this._bot());
    }
  }

  /** The track of the microphone, if there is one. */
  _track() {
    return this._microphone?.getAudioTracks()[0];
  }

  /**
   * Tells the application which track of its microphone is heard on
   * the call, or that none is: one that is muted is none. It is told
   * of each once, as it begins to be heard and as it stops.
   *
   * @param {MediaStreamTrack | undefined} track
   */
  _says(track) {
    const before = this._mine;
    if (before === track) {
      return;
    }
    this._mine = track;
    if (before !== undefined) {
      this._callbacks.onTrackStopped?.(before, LOCAL);
    }
    if (track !== undefined) {
      this._callbacks.onTrackStarted?.(track, LOCAL);
    }
  }

  /**
   * Lets go of the microphone, so that the browser shows its user none
   * in use, and tells the application that its track stopped, if it
   * was told that it had started.
   */
  _releases() {
    for (const one of this._microphone?.getTracks() ?? []) {
      one.stop();
    }
    this._microphone = undefined;
    this._says(undefined);
  }

  /** Whether there is a microphone that still hears. */
  _hasMicrophone() {
    const track = this._track();
    return track !== undefined && track.readyState !== "ended";
  }

  /**
   * Asks the browser for a microphone: the one `device` names, or the
   * one it gives by itself. One that is not given is told of, and is
   * nothing.
   *
   * @param {string} [device]
   * @param {boolean} [orElse] Whether the browser is asked for the one
   *   it gives by itself where `device` is not there. Where it is
   *   refused for another reason, it is not asked again.
   * @returns {Promise<MediaStream | undefined>}
   */
  async _asks(device, orElse = false) {
    const constraints = { ...this._made.constraints, ...(device === undefined ? {} : { deviceId: { exact: device } }) };
    try {
      if (globalThis.navigator?.mediaDevices === undefined) {
        throw new DeviceError(["mic"], "undefined-mediadevices", "this page has no devices to ask for");
      }
      return await microphone(constraints);
    } catch (error) {
      const told =
        error instanceof DeviceError
          ? error
          : new DeviceError(["mic"], kindOf(error), error instanceof Error ? error.message : "no microphone was given");
      if (orElse && device !== undefined && (told.type === "not-found" || told.type === "constraints")) {
        return this._asks();
      }
      this._callbacks.onDeviceError?.(told);
      return undefined;
    }
  }

  /**
   * Opens the microphone the transport has none of yet, and tells the
   * application which it is. The browser is asked once for a call,
   * however many ask for it while its user answers.
   *
   * @returns {Promise<void>}
   */
  _opens() {
    const era = this._era;
    let opening = this._opening;
    if (opening === undefined || opening.era !== era) {
      const done = this._opened(era).finally(() => {
        if (this._opening?.done === done) {
          this._opening = undefined;
        }
      });
      opening = { era, done };
      this._opening = opening;
    }
    return opening.done;
  }

  /**
   * Asks for the microphone the application chose, where it is there,
   * or else for the one the browser gives by itself.
   *
   * @param {number} era The call it is for.
   */
  async _opened(era) {
    const stream = await this._asks(this._chosen, true);
    if (stream === undefined) {
      return;
    }
    if (era !== this._era) {
      // The call it was for was let go of while its user answered.
      for (const one of stream.getTracks()) {
        one.stop();
      }
      return;
    }
    // Its user took as long as they took to allow it, and it may be
    // not to be heard by now.
    const track = stream.getAudioTracks()[0];
    if (track !== undefined) {
      track.enabled = this._enabled;
    }
    this._microphone = stream;
    await this._selected();
  }

  /**
   * Gives the call a microphone to hear with, if there is a call, or
   * one is being made. One the call does not take is told of, and
   * changes nothing.
   *
   * @param {MediaStream} stream
   * @param {number} era The call it is for.
   * @returns {Promise<boolean>} Whether the call took it. A call that
   *   was let go of meanwhile takes nothing, and nothing is told of it.
   */
  async _gives(stream, era) {
    // A call that is being made is given it when it is made.
    await this._calling;
    if (era !== this._era) {
      return false;
    }
    try {
      await this._voice?.hears(stream, false);
      return true;
    } catch (error) {
      const why = error instanceof Error ? error.message : "the call did not take the microphone";
      this._callbacks.onDeviceError?.(new DeviceError(["mic"], "unknown", why));
      return false;
    }
  }

  /** Every device the browser says there is. @returns {Promise<MediaDeviceInfo[]>} */
  async _devices() {
    try {
      return (await globalThis.navigator?.mediaDevices?.enumerateDevices()) ?? [];
    } catch {
      return [];
    }
  }

  /** Tells the application what there is to hear with and to play on. */
  async _lists() {
    const devices = await this._devices();
    this._callbacks.onAvailableMicsUpdated?.(devices.filter((device) => device.kind === "audioinput"));
    this._callbacks.onAvailableSpeakersUpdated?.(devices.filter((device) => device.kind === "audiooutput"));
  }

  /** Tells the application which microphone it is that hears. */
  async _selected() {
    const track = this._track();
    if (track === undefined) {
      return;
    }
    const { deviceId = "", groupId = "" } = track.getSettings();
    const devices = await this._devices();
    const listed = devices.find((device) => device.kind === "audioinput" && device.deviceId === deviceId);
    // One the browser does not list is the one that hears all the same.
    const said = { deviceId, groupId, kind: /** @type {const} */ ("audioinput"), label: track.label };
    const mic = listed ?? { ...said, toJSON: () => said };
    this._mic = mic;
    this._callbacks.onMicUpdated?.(mic);
  }

  /**
   * @override
   */
  get state() {
    return this._state;
  }

  /**
   * @override
   */
  set state(state) {
    if (this.state === state) {
      return;
    }
    this._state = state;
    this._callbacks.onTransportStateChanged?.(state);
  }

  /**
   * @override
   */
  async getAllMics() {
    return (await this._devices()).filter((device) => device.kind === "audioinput");
  }

  /**
   * @override
   * @returns {Promise<MediaDeviceInfo[]>}
   */
  async getAllCams() {
    return [];
  }

  /**
   * @override
   */
  async getAllSpeakers() {
    return (await this._devices()).filter((device) => device.kind === "audiooutput");
  }

  /**
   * Hears with another microphone, on the call there is, on the ones
   * the client comes back on, and on the calls it connects with later
   * for as long as the browser has it. One the browser does not give,
   * or the call does not take, changes nothing.
   *
   * @override
   * @param {string} micId
   */
  async updateMic(micId) {
    const era = this._era;
    const stream = await this._asks(micId);
    if (stream === undefined) {
      return;
    }
    const track = stream.getAudioTracks()[0];
    if (track !== undefined) {
      track.enabled = this._enabled;
    }
    const before = this._microphone;
    if (!(await this._gives(stream, era)) || era !== this._era) {
      // The call did not take it, or was let go of while its user was
      // asked or while it was given it, and what it had with it.
      for (const one of stream.getTracks()) {
        one.stop();
      }
      return;
    }
    // It is the one chosen, for the calls to come too.
    this._chosen = micId;
    this._microphone = stream;
    for (const one of before?.getTracks() ?? []) {
      one.stop();
    }
    // The one before is heard no more, and the application is told
    // which it is that hears before it is told that it does.
    this._says(undefined);
    await this._selected();
    if (this._tellsOfTracks) {
      this._says(this._enabled ? this._track() : undefined);
    }
  }

  /**
   * A call here has no video.
   *
   * @override
   * @param {string} _camId
   */
  updateCam(_camId) {}

  /**
   * Tells the application which device it chose to play on. What the
   * agent says is the application's to play, and so is where: on its
   * element, with `setSinkId`.
   *
   * @override
   * @param {string} speakerId
   */
  async updateSpeaker(speakerId) {
    const devices = await this._devices();
    const speaker = devices.find((device) => device.kind === "audiooutput" && device.deviceId === speakerId);
    if (speaker !== undefined) {
      this._speaker = speaker;
      this._callbacks.onSpeakerUpdated?.(speaker);
    }
  }

  /**
   * @override
   * @returns {MediaDeviceInfo | Record<string, never>}
   */
  get selectedMic() {
    return this._mic ?? {};
  }

  /**
   * @override
   * @returns {MediaDeviceInfo | Record<string, never>}
   */
  get selectedCam() {
    return {};
  }

  /**
   * @override
   * @returns {MediaDeviceInfo | Record<string, never>}
   */
  get selectedSpeaker() {
    return this._speaker ?? {};
  }

  /**
   * Hears the microphone, or does not. A call that had none asks the
   * browser for one when it is first to hear.
   *
   * @override
   * @param {boolean} enable
   */
  async enableMic(enable) {
    this._enabled = enable;
    const era = this._era;
    if (enable && !this._hasMicrophone()) {
      await this._opens();
      const stream = this._microphone;
      if (stream === undefined) {
        return;
      }
      // The call did not take it, and it is let go of: the call
      // listens as it did. A call that was let go of meanwhile took
      // nothing, and what it had is no more this one's to let go of.
      if (!(await this._gives(stream, era)) && era === this._era) {
        this._releases();
      }
    }
    // What it is to be by now: its user may have been asked, and the
    // application may have said otherwise meanwhile.
    const hears = this._enabled;
    const voice = this._voice;
    if (voice !== undefined) {
      voice.muted = !hears;
    }
    const track = this._track();
    if (track === undefined) {
      return;
    }
    track.enabled = hears;
    if (this._tellsOfTracks) {
      this._says(hears ? track : undefined);
    }
  }

  /**
   * @override
   * @param {boolean} enable
   */
  enableCam(enable) {
    if (enable) {
      throw new UnsupportedFeatureError("enableCam", "transport", "a call to a Waveport daemon has no video");
    }
  }

  /**
   * @override
   * @param {boolean} enable
   */
  enableScreenShare(enable) {
    if (enable) {
      throw new UnsupportedFeatureError("enableScreenShare", "transport", "a call to a Waveport daemon shares no screen");
    }
  }

  /**
   * @override
   */
  get isCamEnabled() {
    return false;
  }

  /**
   * Whether the microphone is heard: it is to be, and there is one.
   * A browser that gave none leaves a client that is to be heard
   * unheard, and `enableMic(true)` asks it again.
   *
   * @override
   */
  get isMicEnabled() {
    return this._enabled && this._hasMicrophone();
  }

  /**
   * @override
   */
  get isSharingScreen() {
    return false;
  }

  /**
   * A call carries a voice each way, and nothing to see.
   *
   * @override
   * @returns {import("@pipecat-ai/client-js").MediaSupport}
   */
  get mediaSupport() {
    return { mic: true, cam: false, screenShare: false, botAudio: true, botVideo: false };
  }

  /**
   * @override
   * @returns {import("@pipecat-ai/client-js").Tracks}
   */
  tracks() {
    const local = this._track();
    const heard = this._heard;
    return {
      local: local === undefined ? {} : { audio: local },
      ...(heard === undefined ? {} : { bot: { audio: heard } }),
    };
  }

  /**
   * The client of the session, for what is of Waveport and not of
   * RTVI: the facts of the session as they are (`client.on("fact", listener)`), and
   * the view of it the client keeps.
   */
  get client() {
    return this._client;
  }

  /** What the call is on: a call over WebRTC, or a WebSocket. Nothing while there is none. */
  get over() {
    return this._client?.over;
  }

  /**
   * Where the client is in its session: what another client connects
   * with (`connect({ url, resume })`) to come back to it. It is there
   * while the client is connected, and after it disconnected from a
   * session that goes on (`keepsSession`).
   *
   * @returns {Resume | undefined}
   */
  get resume() {
    return this._client?.resume ?? this._resume;
  }

  /** Stops the agent where it is in what it says. The session goes on. */
  interrupt() {
    this._client?.interrupt();
  }
}
