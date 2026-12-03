export type AudioTrackKind = "dialogue" | "music" | "ambient" | "sfx";

export type TransitionKind = "cut" | "crossfade" | "dip-to-black" | "wipe";

export type FilmRenderMode = "preview" | "shot" | "scene" | "fullFilm";

export interface FilmProjectSchema {
  schemaVersion: number;
  id: string;
  title: string;
  slug: string;
  aspectRatio: string;
  fps: number;
  width: number;
  height: number;
  activeScreenplay: string;
  activeBible: string;
  activeTimeline: string;
  activeAudio: string;
  activeRenderConfig: string;
  sceneIds: string[];
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface ScreenplayCharacterSummary {
  id: string;
  name: string;
  role: string;
  description: string;
}

export interface SceneOutline {
  sceneId: string;
  title: string;
  locationId: string;
  summary: string;
  targetDurationSec: number;
}

export interface DialogueLine {
  id: string;
  sceneId: string;
  shotId?: string;
  characterId: string;
  text: string;
  emotionTag?: string;
  estimatedDurationSec: number;
}

export interface StoryScreenplaySchema {
  schemaVersion: number;
  projectId: string;
  logline: string;
  premise: string;
  genre: string;
  tone: string;
  visualStyle: string;
  paletteHex: string[];
  characters: ScreenplayCharacterSummary[];
  locations: string[];
  sceneOutlines: SceneOutline[];
  dialogueLines: DialogueLine[];
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface CharacterBibleEntry {
  id: string;
  name: string;
  rigRef?: string;
  skinPreset: string;
  expressions: string[];
  voiceId?: string;
  voiceStyle?: string;
  referenceImages: string[];
}

export interface EnvironmentBibleEntry {
  id: string;
  name: string;
  lightingMood: string;
  timeOfDay: string;
  referenceImages: string[];
}

export interface PropBibleEntry {
  id: string;
  name: string;
  assetRef?: string;
  referenceImages: string[];
}

export interface MediaAssetBibleEntry {
  id: string;
  kind: string;
  path: string;
  tags: string[];
}

export interface AudioMotifEntry {
  id: string;
  kind: AudioTrackKind;
  assetPath: string;
  mood: string;
}

export interface AssetBibleSchema {
  schemaVersion: number;
  projectId: string;
  characters: CharacterBibleEntry[];
  environments: EnvironmentBibleEntry[];
  props: PropBibleEntry[];
  mediaAssets: MediaAssetBibleEntry[];
  audioMotifs: AudioMotifEntry[];
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface SceneSchema {
  schemaVersion: number;
  id: string;
  projectId: string;
  order: number;
  title: string;
  locationId: string;
  lightingMood: string;
  timeOfDay: string;
  ambientPreset: string;
  camera180AxisDeg: number;
  shotIds: string[];
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface CameraDirectionSchema {
  framing: string;
  movement: string;
  position: [number, number, number];
  lookAt: [number, number, number];
  fovDeg: number;
  axisDeg: number;
}

export interface ShotCharacterState {
  characterId: string;
  skinPreset: string;
  expression: string;
  costumeChangeExplicit: boolean;
  carriedPropIds: string[];
  facingDeg: number;
  worldPos: [number, number, number];
}

export interface ShotSchema {
  schemaVersion: number;
  id: string;
  sceneId: string;
  title: string;
  durationSec: number;
  silenceAllowed: boolean;
  camera: CameraDirectionSchema;
  characterIds: string[];
  propIds: string[];
  characterStates: ShotCharacterState[];
  motionRef?: string;
  universalMotion?: Record<string, unknown>;
  htmlSceneScript?: string;
  dialogueCues: string[];
  sfxCues: string[];
  renderCacheHash?: string;
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface AudioVolumeKeyframe {
  timeSec: number;
  gainDb: number;
}

export interface AudioDuckingRule {
  triggerTrack: AudioTrackKind;
  targetTrack: AudioTrackKind;
  duckDb: number;
  attackSec: number;
  releaseSec: number;
}

export interface AudioClipSpec {
  id: string;
  track: AudioTrackKind;
  sceneId?: string;
  shotId?: string;
  characterId?: string;
  assetPath: string;
  wordsPath?: string;
  levelsPath?: string;
  startSec: number;
  endSec: number;
  inOffsetSec: number;
  gainDb: number;
  fadeInSec: number;
  fadeOutSec: number;
  allowDialogueOverlap: boolean;
  volumeKeyframes: AudioVolumeKeyframe[];
}

export interface AudioArrangementSchema {
  schemaVersion: number;
  projectId: string;
  clips: AudioClipSpec[];
  duckingRules: AudioDuckingRule[];
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface TimelineTransition {
  kind: TransitionKind;
  durationFrames: number;
}

export interface TimelineVideoClip {
  id: string;
  sceneId: string;
  shotId: string;
  startFrame: number;
  inFrame: number;
  outFrame: number;
  transitionIn?: TimelineTransition;
  locked: boolean;
}

export interface TimelineAudioTrackState {
  track: AudioTrackKind;
  muted: boolean;
  solo: boolean;
}

export interface FilmTimelineSchema {
  schemaVersion: number;
  projectId: string;
  fps: number;
  videoClips: TimelineVideoClip[];
  audioTracks: TimelineAudioTrackState[];
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface RenderConfigSchema {
  schemaVersion: number;
  projectId: string;
  width: number;
  height: number;
  fps: number;
  codec: string;
  qualityPreset: string;
  partialRenderEnabled: boolean;
  loudnormLufs: number;
  peakCeilingDbtp: number;
  revision: number;
  updatedAt: string;
  sourceRevision?: number;
}

export interface LoadedFilmBundle {
  project: FilmProjectSchema;
  screenplay: StoryScreenplaySchema;
  bible: AssetBibleSchema;
  scenes: SceneSchema[];
  shots: ShotSchema[];
  audio: AudioArrangementSchema;
  timeline: FilmTimelineSchema;
  renderConfig: RenderConfigSchema;
  bridgedFromLegacy: boolean;
}
