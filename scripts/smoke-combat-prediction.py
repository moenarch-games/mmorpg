#!/usr/bin/env python3
"""Trace ordinary solo PvE in Chromium against a real hosted Greyhaven with added RTT.

Run after building web/dist. Set MMORPG_COMBAT_RTT_MS to 0, 50, 100 or 150.
Set MMORPG_BASELINE_COMBAT=1 to compare the same hosted route without combat prediction.
"""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import urllib.parse

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("smoke_browser_online", ROOT / "scripts/smoke-browser-online.py")
online = importlib.util.module_from_spec(spec)
spec.loader.exec_module(online)

RTT = int(os.environ.get("MMORPG_COMBAT_RTT_MS", "150"))
BASELINE = os.environ.get("MMORPG_BASELINE_COMBAT") == "1"
MODE = "baseline" if BASELINE else "predicted"
CASE = os.environ.get("MMORPG_COMBAT_CASE", "hit")
DUPLICATE = os.environ.get("MMORPG_COMBAT_DUPLICATE") == "1"
PROFILE = os.environ.get("MMORPG_COMBAT_PROFILE") == "1"
if CASE not in {"hit", "moving", "miss", "denied", "stale", "dodge"}:
    raise ValueError(f"Unknown combat scenario {CASE}")
suffix = f"-{CASE}" if CASE != "hit" else ""
if DUPLICATE:
    suffix += "-duplicate"
if online.RENDERER in ("webgpu", "auto"):
    suffix += f"-{online.RENDERER}"
if PROFILE:
    suffix += "-profile"
online.ARTIFACTS = ROOT / "artifacts" / "solo-combat" / f"browser-{RTT}-{MODE}{suffix}"


class CombatAcceptance(online.OnlineAcceptance):
    @classmethod
    def host_environment(cls):
        return {"MMORPG_CHARACTER_DIR": cls.character_directory.name}

    @classmethod
    def start(cls, dist):
        cls.character_directory = tempfile.TemporaryDirectory(prefix="mmorpg-combat-character-")
        cls.cleanups.append(cls.character_directory.cleanup)
        subprocess.run(
            ["cargo", "test", "--locked", "-p", "mmorpg-client", "--test", "client",
             "solo_combat::seed_browser_character", "--", "--ignored"],
            env=dict(os.environ, MMORPG_COMBAT_CHARACTER_DIR=cls.character_directory.name),
            cwd=ROOT, check=True, timeout=600,
        )
        super().start(dist)
        host = urllib.parse.urlsplit(cls.route)
        proxy = subprocess.Popen(
            [sys.executable, str(ROOT / "scripts/combat-delay-relay.py"),
             "--server-port", str(host.port), "--rtt-ms", str(RTT)],
            stdout=subprocess.PIPE, text=True,
        )
        cls.cleanups.extend([lambda: proxy.wait(timeout=5), proxy.terminate, proxy.stdout.close])
        port = json.loads(proxy.stdout.readline())["port"]
        url = urllib.parse.urlsplit(cls.url)
        query = dict(urllib.parse.parse_qsl(url.query, keep_blank_values=True))
        query.update(server=f"https://127.0.0.1:{port}{host.path}", combat=MODE)
        if PROFILE:
            query["profile"] = ""
        cls.url = urllib.parse.urlunsplit(url._replace(query=urllib.parse.urlencode(query)))

    def player_context(self, animated):
        context = super().player_context(animated)
        context.add_init_script("""localStorage.setItem("mmorpg.online-character-ids.v1",
          JSON.stringify({"aelric-stormward": "online-15140000000000000000000000000000"}));""")
        if DUPLICATE:
            context.add_init_script("""(() => {
              const read = ReadableStreamDefaultReader.prototype.read;
              const copies = new WeakMap();
              const datagramReaders = new WeakSet();
              const Transport = window.WebTransport;
              window.WebTransport = new Proxy(Transport, {construct(Target, args) {
                const transport = Reflect.construct(Target, args, Target);
                const stream = transport.datagrams.readable;
                const getReader = stream.getReader.bind(stream);
                stream.getReader = (...options) => {
                  const reader = getReader(...options);
                  datagramReaders.add(reader);
                  return reader;
                };
                return transport;
              }});
              window.__duplicatedCombatFrames = 0;
              ReadableStreamDefaultReader.prototype.read = async function (...args) {
                if (!datagramReaders.has(this)) { return read.apply(this, args); }
                if (copies.has(this)) {
                  const value = copies.get(this);
                  copies.delete(this);
                  window.__duplicatedCombatFrames += 1;
                  return {done: false, value};
                }
                const result = await read.apply(this, args);
                const bytes = result.value;
                if (window.__duplicateCombatFrames && bytes instanceof Uint8Array
                    && bytes[0] === 3 && (bytes[1] === 2 || bytes[1] === 4)) {
                  copies.set(this, bytes.slice());
                }
                return result;
              };
            })()""")
        return context

    def test_solo_combat(self):
        self.route = self.url
        page = self.open_player("solo-combat", animated=True)
        page.evaluate("""() => window.__valeDebug.worldSource().sendCommand({
          kind: 'select-target', target: {kind: 'creature', id: 108}
        })""")
        self.wait_for(page, """() => {
          const p = window.__valeDebug.worldSource().latestProjection();
          const own = p.units.find('player', p.viewerId), wolf = p.units.find('creature', 108);
          return p.viewer.target?.id === 108 && p.viewer.stance === 'planted' && wolf >= 0
            && Math.hypot(p.units.x(own) - p.units.x(wolf), p.units.z(own) - p.units.z(wolf)) < 185;
        }""")
        if CASE == "moving":
            page.evaluate("""() => new Promise(resolve => {
              const source = window.__valeDebug.worldSource();
              const p = source.latestProjection();
              const own = p.units.find('player', p.viewerId), wolf = p.units.find('creature', 108);
              const facing = Math.round(Math.atan2(p.units.x(wolf) - p.units.x(own),
                p.units.z(wolf) - p.units.z(own)) * 65536 / (2 * Math.PI)) & 65535;
              const move = forward => source.sendCommand({kind: 'move', forward, strafe: 0, facing: (facing + 32768) & 65535});
              const deadline = performance.now() + 3000;
              const gate = setInterval(() => {
                const state = source.latestProjection();
                const units = state.units;
                const target = units.find('creature', 108);
                if (Math.hypot(units.x(target) - units.x(0), units.z(target) - units.z(0)) > 305
                    || performance.now() > deadline) {
                  clearInterval(gate);
                  move(0);
                  resolve();
                } else { move(1); }
              }, 64);
              move(1);
            })""")
            self.wait_for(page, """() => {
              const p = window.__valeDebug.worldSource().latestProjection();
              const units = p.units, wolf = units.find('creature', 108);
              return p.viewer.stance === 'planted' && wolf >= 0
                && (units.vx(wolf) || units.vz(wolf))
                && Math.hypot(units.x(wolf) - units.x(0), units.z(wolf) - units.z(0)) < 275;
            }""")
        evidence = page.evaluate("""scenario => new Promise(resolve => {
          const debug = window.__valeDebug;
          const source = debug.worldSource();
          const p = source.latestProjection();
          const own = p.units.find('player', p.viewerId), wolf = p.units.find('creature', 108);
          const yaw = Math.round(Math.atan2(p.units.x(wolf) - p.units.x(own),
            p.units.z(wolf) - p.units.z(own)) * 65536 / (2 * Math.PI)) & 65535;
          const advance = source.advance.bind(source);
          const trace = [];
          let last = {};
          let impact = null;
          const localImpacts = [];
          let activeImpact = null;
          let previewed = false;
          let dodged = false;
          let wolfMoved = p.units.vx(wolf) !== 0 || p.units.vz(wolf) !== 0;
          window.__valeProfile?.take();
          const at = performance.now();
          source.advance = (...args) => {
            const projections = advance(...args);
            for (const p of projections) {
              const record = p.units.find('creature', 108);
              const hp = record >= 0 ? p.units.healthPercent(record) : null;
              const events = scenario === 'miss' || (last.hp !== undefined && last.hp !== hp)
                ? debug.complete(p).events : p.feedback;
              if (scenario === 'dodge') { dodged ||= p.units.record(0).flags.traversal === 'rolling'; }
              wolfMoved ||= record >= 0 && (p.units.vx(record) !== 0 || p.units.vz(record) !== 0);
              last = {tick: String(p.tick), ack: p.acknowledgedSequence, hp,
                rage: p.viewer.resource.value, xp: p.viewer.experience};
              for (const event of events) {
                trace.push({at: performance.now() - at, tick: String(p.tick), ...event});
              }
            }
            return projections;
          };
          window.__duplicateCombatFrames = true;
          if (scenario === 'stale') {
            source.sendCommand({kind: 'use-ability', ability: 1, target: {kind: 'creature', id: 108}, facing: yaw});
          }
          const sequence = source.sendCommand({
            kind: 'directed-strike', ability: 1, facing: scenario === 'miss' ? (yaw + 32768) & 65535 : yaw, aim: {side: 'centre', height: 'low'},
          });
          const submitted = Array.from(source.combatOverlay() ?? []);
          previewed = submitted[0] >= 0 && submitted[9] >= 0;
          if (scenario === 'dodge') { source.sendCommand({kind: 'roll'}); }
          function frame() {
            const values = Array.from(source.combatOverlay() ?? []);
            const currentImpact = values[5] >= 0 ? values[5] : null;
            if (currentImpact !== null && currentImpact !== activeImpact) {
              localImpacts.push(currentImpact);
              impact ??= {at: performance.now() - at, values};
            }
            activeImpact = currentImpact;
            const elapsed = performance.now() - at;
            const settled = last.ack >= sequence && values.length === 0;
            if (elapsed < 1800 || (!settled && elapsed < 5500)) { requestAnimationFrame(frame); return; }
            window.__duplicateCombatFrames = false;
            source.advance = advance;
            resolve({sequence, impact, trace, last, dodged, wolfMoved, previewed, submitted, overlay: values, frames: window.__valeProfile?.take() ?? [],
              localImpacts, viewerId: p.viewerId,
              initial: {hp: p.units.healthPercent(wolf), rage: p.viewer.resource.value, xp: p.viewer.experience}});
          }
          requestAnimationFrame(frame);
        })""", CASE)
        self.evidence["combat"] = evidence
        if DUPLICATE:
            copies = page.evaluate("window.__duplicatedCombatFrames")
            self.assertGreater(copies, 0)
            self.evidence["duplicatedDatagrams"] = copies
            self.assertLessEqual(len(evidence["localImpacts"]), 1)
        viewer = evidence["viewerId"]
        hits = [e for e in evidence["trace"] if e["kind"] == "damage-dealt"
                and e["source"] == {"kind": "player", "id": viewer}]
        self.assertFalse(evidence["overlay"], "the authority bars should be the only state after settling")
        self.assertEqual(evidence["last"]["xp"], evidence["initial"]["xp"])
        if CASE in {"hit", "moving"}:
            self.assertEqual(len(hits), 1, evidence)
            if CASE == "moving":
                self.assertTrue(evidence["wolfMoved"])
            self.assertLess(evidence["last"]["hp"], evidence["initial"]["hp"])
            if CASE == "hit" and not BASELINE and not DUPLICATE and RTT:
                self.assertIsNotNone(evidence["impact"])
                self.assertLess(evidence["impact"]["at"], hits[0]["at"])
            if evidence["impact"] is not None:
                evidence["correctedDamage"] = evidence["impact"]["values"][7] != hits[0]["amount"]
        elif CASE == "denied":
            self.assertFalse(hits)
            self.assertIsNone(evidence["impact"])
            self.assertTrue(any(event["kind"] == "error" and event["code"] == "not-enough-resource"
                                for event in evidence["trace"]), evidence)
        elif CASE == "stale":
            self.assertEqual(len(hits), 1)
            self.assertEqual(evidence["previewed"], not BASELINE)
            self.assertTrue(any(event["kind"] == "error" and event["code"] in {"not-enough-resource", "not-ready"}
                                for event in evidence["trace"]), evidence)
        elif CASE == "miss":
            self.assertFalse(hits)
            self.assertIsNone(evidence["impact"])
            self.assertTrue(any(event["kind"] == "strike-swept" and event["target"] is None
                                for event in evidence["trace"]), evidence)
        else:
            self.assertTrue(evidence["dodged"], evidence)
            self.assertIsNone(evidence["impact"])
        self.evidence["resume"] = page.evaluate("""() => {
          const p = window.__valeDebug.worldSource().latestProjection();
          window.__actualTransports.at(-1).close({closeCode:0, reason:'verify solo strike is retired'});
          return p.viewerId;
        }""")
        self.wait_for(page, """() => window.__transportKinds.length === 2
          && window.__valeDebug.worldSource().linkState() === 'connected'""")
        self.assertEqual(self.projection(page)["viewerId"], viewer)
        self.assertFalse(page.evaluate("Boolean(window.__valeDebug.worldSource().combatOverlay()?.length)"))


if __name__ == "__main__":
    unittest.main(defaultTest="CombatAcceptance.test_solo_combat", verbosity=2)
