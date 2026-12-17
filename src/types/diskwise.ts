export type SafetyTier = "safe" | "rebuildable" | "guided" | "protected";

export type RuleCategory =
  | "windows_system"
  | "office_social"
  | "browser"
  | "gaming_gpu"
  | "developer";

export type TargetMode =
  | "directory_contents"
  | "directory_self"
  | "file"
  | "glob_dirs"
  | "glob_files";

export type LargeFileCategory =
  | "installer"
  | "disk_image"
  | "archive"
  | "video"
  | "virtual_disk"
  | "ai_model"
  | "other";

export type FindingSeverity = "info" | "warning" | "block";

export type DeleteMode = "permanent" | "recycle_bin";

export interface DriveInfo {
  letter: string;
  rootPath: string;
  label: string;
  fileSystem: string;
  totalBytes: number;
  freeBytes: number;
  usedBytes: number;
  isSystemDrive: boolean;
}

export interface RuntimeInfo {
  isElevated: boolean;
  auditLogDir: string;
  version: string;
}

export interface ScanProgressEvent {
  scanId: string;
  scannedFiles: number;
  scannedDirs: number;
  scannedBytes: number;
  cloudPlaceholderFiles: number;
  cloudPlaceholderBytes: number;
  currentPath: string;
  elapsedMs: number;
}

export interface DirSummary {
  path: string;
  name: string;
  physicalBytes: number;
  fileCount: number;
  dirCount: number;
}

export interface LargeFileEntry {
  path: string;
  name: string;
  parentDir: string;
  extension: string;
  category: LargeFileCategory;
  physicalBytes: number;
  logicalBytes: number;
  isSparseOrCompressed: boolean;
  modifiedUnixSecs: number;
}

export interface ScanSummary {
  scanId: string;
  targetRoot: string;
  drive: DriveInfo;
  scannedPhysicalBytes: number;
  scannedFiles: number;
  scannedDirs: number;
  cloudPlaceholderFiles: number;
  cloudPlaceholderBytes: number;
  skippedReparsePoints: number;
  accessDeniedDirs: number;
  volumeUsedBytes: number;
  unscannedGapBytes: number;
  durationMs: number;
  isElevated: boolean;
  topDirectories: DirSummary[];
  largeFiles: LargeFileEntry[];
  largeFileMinBytes: number;
}

export interface RuleI18nText {
  name: string;
  summary: string;
  why_large: string;
  side_effect?: string | null;
  guide_steps: string[];
}

export interface PreflightFinding {
  severity: FindingSeverity;
  code: string;
  messageZh: string;
  messageEn: string;
}

export interface MatchedTarget {
  path: string;
  mode: TargetMode;
  physicalBytes: number;
  logicalBytes: number;
  fileCount: number;
  label?: string | null;
}

export interface EvaluatedRule {
  id: string;
  category: RuleCategory;
  tier: SafetyTier;
  i18n: Record<string, RuleI18nText>;
  targets: MatchedTarget[];
  totalPhysicalBytes: number;
  totalLogicalBytes: number;
  totalFiles: number;
  hotFileMinutes: number;
  preflightLocked: boolean;
  defaultChecked: boolean;
  findings: PreflightFinding[];
  watchProcesses: string[];
  runningProcesses: string[];
}

export interface TierTotals {
  safeBytes: number;
  safeCount: number;
  rebuildableBytes: number;
  rebuildableCount: number;
  guidedBytes: number;
  guidedCount: number;
  protectedBytes: number;
  protectedCount: number;
}

export interface DiagnosticReport {
  targetRoot: string;
  isElevated: boolean;
  rules: EvaluatedRule[];
  tierTotals: TierTotals;
  headlineZh: string;
  headlineEn: string;
}

export type DirPurpose =
  | "installed_app"
  | "software_container"
  | "portable_app"
  | "game_library"
  | "dev_code"
  | "dev_toolchain"
  | "ai_models"
  | "chat_data"
  | "cloud_download"
  | "media_creative"
  | "personal_data"
  | "backup_vm"
  | "system_core"
  | "disk_wise_data"
  | "unknown";

export interface InstalledAppMatch {
  appId: string;
  displayName: string;
  publisher: string;
  version: string;
  installLocation: string;
  hasUninstaller: boolean;
}

export interface DirInsight {
  path: string;
  name: string;
  physicalBytes: number;
  fileCount: number;
  dirCount: number;
  purpose: DirPurpose;
  tagZh: string;
  tagEn: string;
  descriptionZh: string;
  descriptionEn: string;
  matchedApp?: InstalledAppMatch | null;
  containedAppCount: number;
  sampleChildren: string[];
  canDrillDown: boolean;
}

export interface PersonalFolderStatus {
  id: string;
  labelZh: string;
  labelEn: string;
  currentPath: string;
  defaultCPath: string;
  suggestedTargetPath?: string | null;
  onSystemDrive: boolean;
  onedriveManaged: boolean;
  physicalBytes: number;
  fileCount: number;
  canRestoreToDefault: boolean;
}

export interface FullScanBundle {
  scan: ScanSummary;
  diagnostics: DiagnosticReport;
  dirInsights: DirInsight[];
  personalFolderAlerts: PersonalFolderStatus[];
}

export interface CleanupProgressEvent {
  phase: "cleaning" | "finalizing";
  currentIndex: number;
  totalRules: number;
  currentRuleId: string;
  currentRuleNameZh: string;
  currentRuleNameEn: string;
  processedBytes: number;
  totalBytes: number;
  freedBytesSoFar: number;
  deletedFilesSoFar: number;
  totalFilesExpected: number;
  percent: number;
}

export interface RuleCleanupOutcome {
  ruleId: string;
  ruleNameZh: string;
  ruleNameEn: string;
  deletedFiles: number;
  deletedDirs: number;
  freedBytes: number;
  skippedHotFiles: number;
  skippedLockedFiles: number;
  skippedReparsePoints: number;
  lockingProcesses?: string[];
  blockedReason?: string | null;
}

export interface CleanupAuditReport {
  reportId: string;
  timestampUtc: string;
  targetRoot: string;
  mode: DeleteMode;
  beforeFreeBytes: number;
  afterFreeBytes: number;
  volumeDeltaBytes: number;
  totalFreedBytes: number;
  totalDeletedFiles: number;
  totalSkippedHot: number;
  totalSkippedLocked: number;
  totalSkippedReparse: number;
  durationMs: number;
  items: RuleCleanupOutcome[];
}

export interface CleanupResultBundle {
  audit: CleanupAuditReport;
  diagnostics?: DiagnosticReport | null;
  drives: DriveInfo[];
}

export interface AuditLogMeta {
  reportId: string;
  timestampUtc: string;
  targetRoot: string;
  mode: DeleteMode;
  totalFreedBytes: number;
  totalDeletedFiles: number;
  ruleCount: number;
  filePath: string;
}

// ---------- Restart Manager & Phase 2 Toolbox Types ----------

export interface LockingProcessInfo {
  pid: number;
  appName: string;
  serviceName: string;
}

export type HibernateMode = "off" | "reduced" | "full";

export interface PersonalFolderInfo {
  id: string;
  labelZh: string;
  labelEn: string;
  currentPath: string;
  onSystemDrive: boolean;
  physicalBytes: number;
  fileCount: number;
}

export interface PageFileEntry {
  drive: string;
  path: string;
  initialMb: number;
  maxMb: number;
  systemManaged: boolean;
}

export interface PageFileStatus {
  systemDriveBytes: number;
  automaticManaged: boolean;
  entries: PageFileEntry[];
  candidateDrives: string[];
}

export interface SystemToolboxStatus {
  isElevated: boolean;
  systemDrive: string;
  hiberfilExists: boolean;
  hiberfilBytes: number;
  pagefile: PageFileStatus;
  windowsUpdateCacheBytes: number;
  upgradeRemnantsBytes: number;
  failedBtWsPaths: string[];
  rebootPending: boolean;
  personalFolders: PersonalFolderInfo[];
}

export interface SystemActionResult {
  action: string;
  success: boolean;
  exitCode: number;
  output: string;
  beforeFreeBytes: number;
  afterFreeBytes: number;
}

export type JetBrainsMigrationStage =
  | "not_configured"
  | "waiting_restart"
  | "ready_to_clean_old"
  | "migrated_clean";

export interface JetBrainsIdeStatus {
  folderName: string;
  productName: string;
  configDir: string;
  oldCacheDir: string;
  oldCacheBytes: number;
  configuredSystemPath?: string | null;
  configuredLogPath?: string | null;
  newCacheBytes: number;
  isRunning: boolean;
  oldCacheIdle: boolean;
  stage: JetBrainsMigrationStage;
}

export interface DevEnvTargetStatus {
  id: string;
  name: string;
  mechanism: string;
  envVarName?: string | null;
  currentConfigured?: string | null;
  defaultCPath: string;
  currentCBytes: number;
  suggestedTarget: string;
  isMigratedOffC: boolean;
}

export interface DevMigrationOverview {
  suggestedBaseDir?: string | null;
  jetbrainsIdes: JetBrainsIdeStatus[];
  envTargets: DevEnvTargetStatus[];
}

export interface AppDataFolderCandidate {
  name: string;
  scope: string;
  path: string;
  physicalBytes: number;
  fileCount: number;
  isAlreadyJunction: boolean;
  junctionTarget?: string | null;
  blockedForJunction: boolean;
  blockReasonZh?: string | null;
  blockReasonEn?: string | null;
  lockingProcesses: LockingProcessInfo[];
}

export interface JunctionMigrationRecord {
  id: string;
  name: string;
  scope: string;
  sourcePath: string;
  targetPath: string;
  sizeBytes: number;
  migratedAtUtc: string;
}

export interface JunctionMigrationStatus {
  record: JunctionMigrationRecord;
  sourceIsJunction: boolean;
  targetExists: boolean;
  currentTargetBytes: number;
}

export interface InterruptedMigrationItem {
  kind: "backup_orphaned" | "backup_leftover" | "partial_copy" | string;
  name: string;
  remnantPath: string;
  originalPath?: string | null;
  sizeBytes: number;
  summaryZh: string;
  summaryEn: string;
  actionZh: string;
  actionEn: string;
}

export interface AppDataScanOverview {
  suggestedTargetRoot?: string | null;
  candidates: AppDataFolderCandidate[];
  activeMigrations: JunctionMigrationStatus[];
  interruptedItems: InterruptedMigrationItem[];
}

export interface MigrationPreflightResult {
  path: string;
  ok: boolean;
  physicalBytes: number;
  lockingProcesses: LockingProcessInfo[];
  errorMessage?: string | null;
}

export interface MigrationProgressEvent {
  operation: "migrate" | "restore";
  name: string;
  phase: string;
  copiedBytes: number;
  totalBytes: number;
  speedBytesPerSec: number;
  etaSecs: number;
  paused: boolean;
}

// ---------- AI Smart Diagnose (BYOK, Privacy-Redacted) ----------

export interface AiProviderConfig {
  presetId: string;
  baseUrl: string;
  apiKey: string;
  model: string;
}

export interface DiagnosisContext {
  originalPath: string;
  redactedPath: string;
  name: string;
  isDirectory: boolean;
  physicalBytes: number;
  fileCount?: number | null;
  sampleChildren: string[];
  sampleNested: string[];
  topExtensions: string[];
  promptText: string;
}

export interface AiDiagnosisResult {
  identity: string;
  safetyTier: SafetyTier;
  canDeleteDirectly: boolean;
  explanation: string;
  risks: string;
  recommendedSteps: string[];
  confidence: string;
  modelUsed: string;
  latencyMs: number;
  rawFallback?: string | null;
}

export interface AiDiagnoseTarget {
  path: string;
  name: string;
  knownBytes?: number;
  knownFiles?: number;
}

// ---------- C: Partition Expansion Advisor & Safe Native Expander ----------

export interface PartitionSegment {
  partitionNumber?: number | null;
  driveLetter?: string | null;
  label: string;
  kind:
    | "system"
    | "data"
    | "efi"
    | "reserved"
    | "recovery"
    | "oem"
    | "unallocated"
    | "other"
    | string;
  offsetBytes: number;
  sizeBytes: number;
  freeBytes?: number | null;
  isSystemPartition: boolean;
  isBlockingSystemExpand: boolean;
  isAdjacentUnallocated: boolean;
}

export interface PhysicalDiskLayout {
  diskNumber: number;
  friendlyName: string;
  partitionStyle: string;
  busType: string;
  sizeBytes: number;
  containsSystemDrive: boolean;
  segments: PartitionSegment[];
}

export interface BitLockerInfo {
  status: "off" | "on" | "suspended" | "unknown" | string;
  detailZh: string;
  detailEn: string;
}

export interface DiskPartitionOverview {
  systemDriveLetter: string;
  systemDiskNumber?: number | null;
  disks: PhysicalDiskLayout[];
  scenario:
    | "can_extend_now"
    | "blocked_by_data_partition"
    | "blocked_by_recovery"
    | "separate_physical_disk"
    | "no_extra_space"
    | string;
  canExtendNatively: boolean;
  nativeExtendableBytes: number;
  blockingPartitionLabel?: string | null;
  bitlocker: BitLockerInfo;
  verdictTitleZh: string;
  verdictTitleEn: string;
  verdictDetailZh: string;
  verdictDetailEn: string;
  safeStepsZh: string[];
  safeStepsEn: string[];
}

export interface OemMovedFolderInfo {
  name: string;
  sourcePath: string;
  targetPath: string;
  bytes: number;
  files: number;
}

export interface OemBackupMoveResult {
  movedItems: OemMovedFolderInfo[];
  totalMovedBytes: number;
  totalFiles: number;
  sourceFullyRemoved: boolean;
  noteZh: string;
  noteEn: string;
}

export interface OemBackupMoveBundle {
  result: OemBackupMoveResult;
  diagnostics?: DiagnosticReport | null;
  drives: DriveInfo[];
}
