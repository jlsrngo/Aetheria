import { describe, it, expect, vi, afterEach } from "vitest";
import {
  HtmlFilmStage,
  loadWorkspaceHtmlFilm,
  prepareInjectedHtml,
  resolveWorkspaceAssetUrl,
  type HtmlFilmDescriptor,
} from "./HtmlFilmStage";
import {
  STAGE_MSG_CAPTURE_FRAME,
  STAGE_MSG_CAPTURE_FRAME_RESULT,
  captureStageIframeFrame,
} from "./htmlStageBridge";
import { isFilmSourceFile } from "../../hooks/useStudioFilmLoader";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("HtmlFilmStage utilities", () => {
  it("requests /api/studio/film-bundle so Axum returns JSON instead of HTML SPA fallback", async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ exists: false }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      })
    );
    vi.stubGlobal("fetch", fetchMock);

    const film = await loadWorkspaceHtmlFilm();
    expect(film).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(String(fetchMock.mock.calls[0]?.[0])).toContain("/api/studio/film-bundle");
  });

  it("throws a clear error instead of raw JSON syntax crash if endpoint returns non-JSON HTML", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue(
        new Response("<!doctype html><html></html>", {
          status: 200,
          headers: { "Content-Type": "text/html" },
        })
      )
    );

    await expect(loadWorkspaceHtmlFilm()).rejects.toThrow(
      /Invalid JSON from \/api\/studio\/film-bundle/
    );
  });
  it("resolves workspace-relative audio and image URLs with active directory isolation", () => {
    const url = resolveWorkspaceAssetUrl("/audio/scene1.wav", "D:/Projects/MyVideo");
    expect(url).toBe(
      "/api/studio/ws-asset/audio/scene1.wav?directory=D%3A%2FProjects%2FMyVideo"
    );

    expect(resolveWorkspaceAssetUrl("https://example.com/clip.mp4")).toBe(
      "https://example.com/clip.mp4"
    );
  });

  it("injects runtime asset shim and ordered inline scripts while stripping duplicate external script tags", () => {
    const film: HtmlFilmDescriptor = {
      exists: true,
      activeDir: "D:/Projects/MyVideo",
      filmRoot: "D:/Projects/MyVideo",
      title: "Custom Film",
      width: 1080,
      height: 1920,
      fps: 30,
      duration: 10,
      totalFrames: 300,
      scenes: [],
      rawHtml:
        '<!DOCTYPE html><html><head><script src="/script/scene1.js"></script></head><body><canvas id="c"></canvas></body></html>',
      scripts: [
        {
          name: "scene1.js",
          relativePath: "script/scene1.js",
          code: "window.__sceneLoaded = true;",
        },
      ],
    };

    const html = prepareInjectedHtml(film);
    expect(html).not.toContain('src="/script/scene1.js"');
    expect(html).toContain("window.__resolveAssetUrl");
    expect(html).toContain("data-aetheria-stage-chrome");
    expect(html).toContain("__aetheriaHostTime");
    expect(html).toContain('data-script="scene1.js"');
    expect(html).toContain("window.__sceneLoaded = true;");
  });

  it("strips external Three.js CDN script tags when offline three.min.js is already bundled", () => {
    const html = prepareInjectedHtml({
      exists: true,
      activeDir: "D:/Projects/Film3D",
      filmRoot: "D:/Projects/Film3D",
      title: "3D WebGL Film",
      width: 1080,
      height: 1920,
      fps: 30,
      duration: 8,
      totalFrames: 240,
      scenes: [],
      rawHtml:
        '<!DOCTYPE html><html><head><script src="https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js"></script><script src="/script/scene1.js"></script></head><body><canvas id="c"></canvas></body></html>',
      scripts: [
        { name: "three.min.js", relativePath: "script/three.min.js", code: "window.THREE={};" },
        { name: "scene1.js", relativePath: "script/scene1.js", code: "window.__ok=true;" },
      ],
    });

    expect(html).not.toContain("cdnjs.cloudflare.com");
    expect(html).toContain('data-script="three.min.js"');
    expect(html.indexOf('data-script="three.min.js"')).toBeLessThan(
      html.indexOf('data-script="scene1.js"')
    );
  });

  it("inlines body script tags in place so they run after the body canvas exists", () => {
    const html = prepareInjectedHtml({
      exists: true,
      activeDir: "D:/Projects/Stock",
      filmRoot: "D:/Projects/Stock",
      title: "Stock Loop",
      width: 1920,
      height: 1080,
      fps: 30,
      duration: 12,
      scenes: [],
      totalFrames: 360,
      rawHtml:
        '<!doctype html><html><head><style>body{}</style></head><body><canvas id="stage"></canvas><script src="script/scene1.js"></script><script src="script/aetheria-motion.js"></script></body></html>',
      scripts: [
        { name: "aetheria-motion.js", relativePath: "script/aetheria-motion.js", code: "window.renderAt=function(){};" },
        { name: "scene1.js", relativePath: "script/scene1.js", code: "var s='$&$1';document.getElementById('stage');" },
      ],
    });

    const canvasIdx = html.indexOf('<canvas id="stage">');
    const sceneIdx = html.indexOf('data-script="scene1.js"');
    const motionIdx = html.indexOf('data-script="aetheria-motion.js"');
    expect(canvasIdx).toBeGreaterThan(html.indexOf("</head>"));
    expect(sceneIdx).toBeGreaterThan(canvasIdx);
    expect(motionIdx).toBeGreaterThan(sceneIdx);
    expect(html.match(/data-script="scene1\.js"/g)).toHaveLength(1);
    expect(html).toContain("var s='$&$1';");
    expect(html).not.toContain('src="script/');
  });

  it("matches only film source edits for live Studio reload", () => {
    expect(isFilmSourceFile("index.html")).toBe(true);
    expect(isFilmSourceFile("script/scene3.js")).toBe(true);
    expect(isFilmSourceFile("E:\\JS\\Aetheria-Workspace\\script\\scene1.js")).toBe(true);
    expect(isFilmSourceFile("audio/scene1.words.json")).toBe(true);
    expect(isFilmSourceFile("audio/sfx_wind.wav")).toBe(false);
    expect(isFilmSourceFile("ref/ref_screenshot.png")).toBe(false);
  });

  it("exposes HtmlFilmStage as forwardRef and returns null safely when iframe is absent", async () => {
    expect(HtmlFilmStage).toBeDefined();
    await expect(captureStageIframeFrame(null, 0)).resolves.toBeNull();
    expect(STAGE_MSG_CAPTURE_FRAME).toBe("aetheria:captureFrame");
    expect(STAGE_MSG_CAPTURE_FRAME_RESULT).toBe("aetheria:captureFrameResult");
  });

  it("injects STAGE_MSG_SYNC_PROPS and forwards stageProps through createHtmlFilmComponent", async () => {
    const {
      STAGE_MSG_SYNC_PROPS,
      buildSandboxStageBridgeScript,
    } = await import("./htmlStageBridge");
    const { createHtmlFilmComponent } = await import("./HtmlFilmStage");
    const bridge = buildSandboxStageBridgeScript();
    expect(bridge).toContain(STAGE_MSG_SYNC_PROPS);
    expect(bridge).toContain("__nexusMotionOverrides");

    const Bound = createHtmlFilmComponent({
      exists: true,
      activeDir: "D:/Projects/Props",
      filmRoot: "D:/Projects/Props",
      title: "Props Test",
      width: 1280,
      height: 720,
      fps: 24,
      duration: 5,
      totalFrames: 120,
      scenes: [],
      rawHtml: "<html><body></body></html>",
      scripts: [],
    });
    const el = Bound({ fcurveChannels: [] }) as { props?: { stageProps?: Record<string, unknown> } };
    expect(el?.props?.stageProps).toEqual({ fcurveChannels: [] });
  });
});

