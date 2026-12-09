export interface TauriInternals {
  invoke?: <T = unknown>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
}

export interface IpcHttpResponse {
  status: number;
  statusText: string;
  headers: Record<string, string>;
  body: string;
  ok: boolean;
}

export interface DesktopCredentials {
  engineUrl?: string;
  user?: string;
  password?: string;
}

export interface DesktopFolderEntry {
  name: string;
  path: string;
  type: "file" | "directory";
  isDir?: boolean;
  ext?: string;
  children?: DesktopFolderEntry[];
  size?: number;
}

export interface DesktopFolderTreeResult {
  success?: boolean;
  tree?: DesktopFolderEntry[];
  error?: string;
}

export interface DesktopFileReadResult {
  success?: boolean;
  content?: string;
  encoding?: string;
  dataUrl?: string;
  error?: string;
}

export interface DesktopMutationResult {
  success?: boolean;
  ok?: boolean;
  path?: string | null;
  created?: string[];
  error?: string;
}

export interface DesktopEngineInfo {
  runtime?: string;
  engine?: string;
  desktop?: string;
  engines?: string;
  os?: string;
  port?: number;
  host?: string;
  version?: string;
  healthy?: boolean;
  [key: string]: unknown;
}

export interface EngineEventData {
  id?: string;
  type?: string;
  sessionID?: string;
  sessionId?: string;
  parentSessionId?: string;
  title?: string;
  app?: string;
  path?: string;
  TargetFile?: string;
  filePath?: string;
  targetFile?: string;
  outputPath?: string;
  output_path?: string;
  composition_id?: string;
  pattern?: string;
  file?: string;
  content?: string;
  callID?: string;
  toolName?: string;
  name?: string;
  tool?: string;
  status?: string | { type?: string };
  preview?: string;
  args?: Record<string, unknown>;
  input?: Record<string, unknown>;
  command?: string;
  questions?: Array<Record<string, unknown>>;
  answers?: string[][];
  toolOutputs?: unknown[];
  percent?: number;
  renderedFrames?: number;
  totalFrames?: number;
  message?: string;
  error?: { message?: string; type?: string };
  category?: string;
  retryable?: boolean;
  finish?: string;
  continuing?: boolean;
  text?: string;
  delta?: string;
  agent?: string;
  summary?: boolean;
  mode?: string;
  [key: string]: unknown;
}

export interface EngineStreamEvent<TData = EngineEventData> {
  type: string;
  data?: TData;
  sessionID?: string;
  callID?: string;
  id?: string;
  name?: string;
  tool?: string;
  finish?: string;
  preview?: string;
  percent?: number;
  renderedFrames?: number;
  totalFrames?: number;
  error?: { message?: string; type?: string };
  input?: Record<string, unknown>;
  payload?: {
    type?: string;
    sessionID?: string;
    parentSessionId?: string;
    agent?: string;
    summary?: boolean;
    mode?: string;
    _ui?: { type: string; data?: TData };
    properties?: EngineEventData;
    data?: EngineEventData;
    [key: string]: unknown;
  };
  properties?: EngineEventData;
  _ui?: { type: string; data?: TData };
  agent?: string;
  delta?: string;
  summary?: boolean;
  [key: string]: unknown;
}

export interface DesktopSystemInfo {
  runtime?: string;
  engine?: string;
  desktop?: string;
  engines?: string;
  os?: string;
}

export interface AetheriaDesktopBridge {
  isDesktop: boolean;
  platform: string;
  runtime: string;
  minimize: () => Promise<void>;
  maximize: () => Promise<void>;
  close: () => Promise<void>;
  quit?: () => Promise<void>;
  startDrag: () => void;
  isMaximized: () => Promise<boolean>;
  onMaximizedChange: (cb: (maximized: boolean) => void) => () => void;
  pickFolder: () => Promise<{ path: string | null }>;
  getFolderTree: (folderPath: string) => Promise<DesktopFolderTreeResult | null>;
  initWorkspace: (folderPath: string) => Promise<DesktopMutationResult | null>;
  readFile: (filePath: string) => Promise<DesktopFileReadResult | null>;
  writeFile: (filePath: string, content: string) => Promise<DesktopMutationResult | null>;
  createFolder: (folderPath: string) => Promise<DesktopMutationResult | null>;
  backupFolder: (sourcePath?: string) => Promise<DesktopMutationResult | null>;
  deletePath: (targetPath: string) => Promise<DesktopMutationResult | null>;
  renamePath: (oldPath: string, newPath: string) => Promise<DesktopMutationResult | null>;
  openPath: (filePath: string) => Promise<DesktopMutationResult | null | void>;
  openExcelNative?: (filePath: string) => Promise<DesktopMutationResult | null | void>;
  openWordNative?: (filePath: string) => Promise<DesktopMutationResult | null | void>;
  openPptNative?: (filePath: string) => Promise<DesktopMutationResult | null | void>;
  readBinaryFile: (filePath: string) => Promise<DesktopFileReadResult | null>;
  readClipboardImage: () => Promise<string | null>;
  getEngineInfo: () => Promise<DesktopEngineInfo | null>;
  getSystemInfo?: () => DesktopSystemInfo;
  ping: () => Promise<string>;
  credentials?: () => DesktopCredentials | undefined;
  engineFetch?: (url: string, init?: Record<string, unknown>) => Promise<IpcHttpResponse>;
  bridgeFetch?: (url: string, init?: Record<string, unknown>) => Promise<IpcHttpResponse>;
  startEngineSSE?: (channel: string, url: string, extraHeaders?: Record<string, string>) => Promise<void>;
  onEngineSSE?: (channel: string, cb: (parsed: EngineStreamEvent) => void) => () => void;
  stopEngineSSE?: (channel: string) => void;
  setTheme?: (theme: "dark" | "light") => Promise<void>;
  resetZoom?: () => void;
  notify?: (payload: { title?: string; body?: string }) => void;
}
