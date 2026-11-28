// @ts-check
// What the browser tests with Pipecat's client on a page have in
// common (`sdks/pipecat-stock`, `sdks/pipecat-transport`): the page
// that is served, what the client told its application as it is read
// from outside the page, and what a call with the stand-in daemon is
// held to. An application is to be told the same whichever transport
// it calls the daemon with, so both tests ask the same of it here.

import assert from "node:assert/strict";
import { createServer } from "node:http";

/** The version of RTVI that is spoken to a client of Pipecat's. */
export const RTVI = "2.3.0";

/** What the agent says first, is asked and answers, as the stand-ins have it. */
export const GREETING = "Good morning.";
export const QUESTION = "What time is it right now?";
export const ANSWER = "It is ten past three. Goodbye!";

/** What a client writes, which is not what the recogniser hears. */
export const WRITTEN = "What time is it, please?";

/** What a client tells its application of what an agent says. */
export const SAID_BY_AN_AGENT = Object.freeze([
  "onBotStartedSpeaking",
  "onBotStoppedSpeaking",
  "onBotLlmStarted",
  "onBotLlmStopped",
  "onBotLlmText",
  "onBotTtsStarted",
  "onBotTtsStopped",
  "onBotTtsText",
  "onBotOutput",
]);

/**
 * Serves a page from an address of its own, as an application's is.
 *
 * @param {Record<string, [string, string | Uint8Array]>} pages What is
 *   served at each path: of what type it is, and the thing itself.
 * @returns {Promise<{ address: string, close: () => Promise<void> }>}
 */
export async function served(pages) {
  const server = createServer((request, response) => {
    const page = pages[new URL(request.url ?? "/", "http://page").pathname];
    if (page === undefined) {
      response.writeHead(404).end();
    } else {
      response.writeHead(200, { "Content-Type": page[0], "Cache-Control": "no-store" }).end(page[1]);
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(undefined)));
  const { port } = /** @type {import("node:net").AddressInfo} */ (server.address());
  return {
    address: `http://127.0.0.1:${port}`,
    close: () => new Promise((resolve) => server.close(() => resolve(undefined))),
  };
}

/**
 * The sessions the daemon has.
 *
 * @param {string} address
 * @returns {Promise<any[]>}
 */
export async function sessions(address) {
  const answered = await fetch(`${address}/v1/sessions`);
  return (await answered.json()).sessions;
}

/**
 * Waits until the daemon has `count` sessions.
 *
 * @param {string} address
 * @param {number} count
 */
export async function hasSessions(address, count) {
  const began = Date.now();
  for (;;) {
    const has = await sessions(address);
    if (has.length === count) {
      return has;
    }
    assert.ok(Date.now() - began < 10_000, `the daemon has ${JSON.stringify(has)}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

/**
 * Has the daemon make a session of its agent, as the server of an
 * application does.
 *
 * @param {string} address
 * @returns {Promise<{ session: string, token: string }>}
 */
export async function makes(address) {
  const json = { "Content-Type": "application/json" };
  const made = await fetch(`${address}/v1/sessions`, { method: "POST", headers: json, body: '{"agent":"desk"}' });
  assert.equal(made.status, 201);
  const { session, client_token: token } = await made.json();
  return { session, token };
}

/**
 * What a session says of itself to whoever follows it, until `last`
 * is in it.
 *
 * @param {string} address
 * @param {string} session
 * @param {string} last
 */
export async function follows(address, session, last) {
  const within = AbortSignal.timeout(10_000);
  const answered = await fetch(`${address}/v1/sessions/${session}/events`, { signal: within });
  assert.equal(answered.status, 200);
  let said = "";
  for await (const part of /** @type {any} */ (answered.body).pipeThrough(new TextDecoderStream())) {
    said += part;
    if (said.includes(last)) {
      return said;
    }
  }
  throw new Error(`the session never said ${last}: ${said}`);
}

/**
 * An application on a page: Pipecat's client, and what it told its
 * application, which the page keeps under one name (`support/told.js`).
 */
export class Application {
  /**
   * @param {import("./browser.js").Browser} browser
   * @param {string} held Where the page keeps it: `window.stock`.
   */
  constructor(browser, held) {
    this.browser = browser;
    this.held = held;
  }

  /** What the page says of where it is, for whoever reads that something did not come about. */
  get shown() {
    return `({
      state: ${this.held}?.client?.state,
      told: ${this.held}?.told.map(([name, first]) => name + " " + JSON.stringify(first ?? "").slice(0, 80)).slice(-40),
      asked: window.asked,
      peers: window.peers?.map((peer) => peer.connectionState),
    })`;
  }

  /**
   * What comes of `promise` on the page, which is to come within a
   * moment: a client that waits for ever for its server says nothing.
   *
   * @param {string} promise
   * @param {string} what What is waited for, for whoever reads that it did not come.
   * @returns {Promise<any>}
   */
  async comes(promise, what) {
    const came = await this.browser.does(`Promise.race([
      (${promise}).then(
        (value) => ({ came: true, value }),
        (refused) => ({ came: false, why: String(refused?.stack ?? refused) }),
      ),
      new Promise((resolve) => setTimeout(() => resolve({ came: false, why: "nothing came of it" }), 20000)),
    ])`);
    if (came.came !== true) {
      const page = await this.browser.does(`JSON.stringify(${this.shown}, null, 1)`);
      throw new Error(`${what} did not come about: ${came.why}\n${page}\n${this.browser.noted.join("\n")}`);
    }
    return came.value;
  }

  /**
   * Whether the client told its application `name`, at least `times`
   * times: something the page can be asked.
   *
   * @param {string} name
   * @param {number} [times]
   */
  told(name, times = 1) {
    return `${this.held}.told.filter(([name]) => name === ${JSON.stringify(name)}).length >= ${times}`;
  }

  /**
   * What the client told its application under `name`: what each call
   * was given first.
   *
   * @param {string} name
   * @returns {Promise<any[]>}
   */
  tellings(name) {
    return this.browser.does(
      `${this.held}.told.filter(([name]) => name === ${JSON.stringify(name)}).map(([, first]) => first ?? null)`,
    );
  }

  /**
   * The names of what the client told its application, in order.
   *
   * @returns {Promise<string[]>}
   */
  names() {
    return this.browser.does(`${this.held}.told.map(([name]) => name)`);
  }

  /**
   * The client is ready on a call: it was answered that it was, in the
   * version of RTVI that is spoken here and by `library`, and it was
   * told nothing went wrong.
   *
   * @param {any} ready What its `connect` came to.
   * @param {string} library Who answered that it was.
   */
  async isReady(ready, library) {
    assert.equal(ready?.version, RTVI, JSON.stringify(ready));
    assert.equal(ready.about?.library, library, JSON.stringify(ready));
    assert.equal(await this.browser.does(`${this.held}.client.state`), "ready");
    assert.equal(await this.browser.does(`${this.held}.client.connected`), true);
    const [told] = await this.tellings("onBotReady");
    assert.equal(told?.version, RTVI, JSON.stringify(told));
  }

  /**
   * The client was told the agent's greeting, as text that was spoken
   * and that no model wrote.
   */
  async wasGreeted() {
    await this.browser.until(this.told("onBotStoppedSpeaking"), "the end of the greeting");
    const outputs = await this.tellings("onBotOutput");
    const shown = JSON.stringify(outputs);
    assert.equal(outputs[0]?.text, GREETING, shown);
    assert.equal(outputs[0]?.will_be_spoken, true, shown);
    assert.equal(outputs.at(-1)?.spoken_status, "completed", shown);
    assert.deepEqual(await this.tellings("onBotLlmText"), []);
    const order = await this.names();
    const places = ["onBotTtsStarted", "onBotStartedSpeaking", "onBotTtsStopped", "onBotStoppedSpeaking"].map((name) =>
      order.indexOf(name),
    );
    assert.deepEqual(
      places,
      places.toSorted((a, b) => a - b),
      JSON.stringify(order),
    );
    assert.ok((places[0] ?? -1) >= 0, JSON.stringify(order));
  }

  /**
   * The client was told the answer, from the model to the last word
   * that was heard, with the tool the agent called by its name alone,
   * and then that its bot left: it let go of its call, and the daemon
   * has no session any more.
   *
   * @param {string} address Where the daemon is.
   */
  async wasAnsweredAndLeft(address) {
    await this.browser.until(this.told("onDisconnected"), "the end of the call");
    const order = await this.names();
    const shown = JSON.stringify(order);
    const outputs = await this.tellings("onBotOutput");
    const answer = outputs.filter((output) => output.spoken_status === "new" && output.text !== GREETING);
    assert.equal(answer.map((output) => output.text).join(""), ANSWER, JSON.stringify(outputs));
    assert.equal((await this.tellings("onBotLlmText")).map((said) => said.text).join(""), ANSWER);
    const heard = (await this.tellings("onBotTtsText")).map((said) => said.text).join("");
    assert.ok(heard.endsWith(ANSWER), heard);
    for (const [begins, ends] of [
      ["onBotLlmStarted", "onBotLlmStopped"],
      ["onBotTtsStarted", "onBotTtsStopped"],
      ["onBotStartedSpeaking", "onBotStoppedSpeaking"],
    ]) {
      const count = (/** @type {string | undefined} */ name) => order.filter((told) => told === name).length;
      assert.ok(count(begins) > 0 && count(begins) === count(ends), `${begins}: ${shown}`);
    }
    // The tool that ends the call, by its name: nothing of what it was
    // given or answered.
    const [called] = await this.tellings("onLLMFunctionCallStarted");
    assert.deepEqual(called, { function_name: "end_call" }, shown);
    const [stopped] = await this.tellings("onLLMFunctionCallStopped");
    assert.equal(stopped?.function_name, "end_call", shown);
    assert.equal(stopped.cancelled, false);
    assert.equal(stopped.result, undefined);
    // Its bot left, and it left: in that order, and with nothing wrong.
    assert.ok(order.indexOf("onBotDisconnected") >= 0, shown);
    assert.ok(order.indexOf("onBotDisconnected") < order.lastIndexOf("onDisconnected"), shown);
    for (const wrong of ["onError", "onMessageError", "onDeviceError", "onUnsupportedFeature"]) {
      assert.deepEqual(await this.tellings(wrong), [], wrong);
    }
    assert.equal(await this.browser.does(`${this.held}.client.state`), "disconnected");
    await hasSessions(address, 0);
  }

  /**
   * What the client told its application of what was said to the
   * agent, once it was a turn: as what was said or written
   * (`onUserInput`), and as the older message has it
   * (`onUserTranscript`).
   */
  async turns() {
    const final = (/** @type {{ final: boolean }} */ said) => said.final === true;
    return {
      inputs: (await this.tellings("onUserInput")).filter(final),
      transcripts: (await this.tellings("onUserTranscript")).filter(final),
    };
  }
}
