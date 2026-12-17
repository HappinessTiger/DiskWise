import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AiDiagnosisResult,
  AiProviderConfig,
  AppDataScanOverview,
  AuditLogMeta,
  CleanupAuditReport,
  CleanupProgressEvent,
  CleanupResultBundle,
  DeleteMode,
  DevEnvTargetStatus,
  DevMigrationOverview,
  DiagnosisContext,
  DiagnosticReport,
  DirInsight,
  DiskPartitionOverview,
  DriveInfo,
  FullScanBundle,
  HibernateMode,
  JetBrainsIdeStatus,
  JunctionMigrationRecord,
  LockingProcessInfo,
  MigrationPreflightResult,
  MigrationProgressEvent,
  OemBackupMoveBundle,
  PersonalFolderStatus,
  RuntimeInfo,
  ScanProgressEvent,
  SystemActionResult,
  SystemToolboxStatus,
} from "@/types/diskwise";

export const api = {
  getDrives: () => invoke<DriveInfo[]>("get_drives"),
  getRuntimeInfo: () => invoke<RuntimeInfo>("get_runtime_info"),
  startScan: (targetRoot: string, largeFileMinBytes?: number) =>
    invoke<FullScanBundle>("start_scan", { targetRoot, largeFileMinBytes }),
  cancelScan: () => invoke<void>("cancel_scan"),
  refreshDiagnostics: (targetRoot?: string) =>
    invoke<DiagnosticReport>("refresh_diagnostics", { targetRoot }),
  runCleanup: (ruleIds: string[], mode: DeleteMode) =>
    invoke<CleanupResultBundle>("run_cleanup", { ruleIds, mode }),
  getAuditLogs: () => invoke<AuditLogMeta[]>("get_audit_logs"),
  getAuditLogDetail: (reportId: string) =>
    invoke<CleanupAuditReport>("get_audit_log_detail", { reportId }),
  openInExplorer: (path: string) => invoke<void>("open_in_explorer", { path }),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  launchCleanmgr: (driveLetter?: string) =>
    invoke<void>("launch_cleanmgr", { driveLetter }),
  openWindowsStorageSettings: () =>
    invoke<void>("open_windows_storage_settings"),
  openWindowsAppsSettings: () => invoke<void>("open_windows_apps_settings"),
  relaunchAsAdmin: () => invoke<void>("relaunch_as_admin"),
  launchFailedUpgradeCleanup: () =>
    invoke<string[]>("launch_failed_upgrade_cleanup"),

  // Restart Manager & Phase 2 Toolbox APIs
  checkLockingProcesses: (path: string) =>
    invoke<LockingProcessInfo[]>("check_locking_processes", { path }),
  getSystemToolboxStatus: () =>
    invoke<SystemToolboxStatus>("get_system_toolbox_status"),
  setHibernationMode: (mode: HibernateMode) =>
    invoke<SystemActionResult>("set_hibernation_mode", { mode }),
  relocatePagefile: (targetDrive: string) =>
    invoke<SystemActionResult>("relocate_pagefile", { targetDrive }),
  resetPagefileAuto: () =>
    invoke<SystemActionResult>("reset_pagefile_auto"),
  getDiskPartitionLayout: () =>
    invoke<DiskPartitionOverview>("get_disk_partition_layout"),
  extendSystemPartitionNative: () =>
    invoke<SystemActionResult>("extend_system_partition_native"),
  openDiskManagement: () => invoke<void>("open_disk_management"),
  getSuggestedOemBackupRoot: () =>
    invoke<string>("get_suggested_oem_backup_root"),
  migrateOemDriverBackups: (sourcePaths: string[], targetRoot: string) =>
    invoke<OemBackupMoveBundle>("migrate_oem_driver_backups", {
      sourcePaths,
      targetRoot,
    }),
  queryVssStorage: () => invoke<SystemActionResult>("query_vss_storage"),
  resetWuCache: () => invoke<SystemActionResult>("reset_wu_cache"),
  launchDismCleanup: () => invoke<void>("launch_dism_cleanup"),
  getDevMigrationOverview: () =>
    invoke<DevMigrationOverview>("get_dev_migration_overview"),
  configureJetBrainsMigration: (folderName: string, targetBaseDir: string) =>
    invoke<JetBrainsIdeStatus>("configure_jetbrains_migration", {
      folderName,
      targetBaseDir,
    }),
  cleanJetBrainsOldCache: (folderName: string) =>
    invoke<number>("clean_jetbrains_old_cache", { folderName }),
  applyDevEnvMigration: (toolId: string, newTargetPath: string) =>
    invoke<DevEnvTargetStatus>("apply_dev_env_migration", {
      toolId,
      newTargetPath,
    }),
  scanAppDataJunctionCandidates: (minBytes?: number) =>
    invoke<AppDataScanOverview>("scan_appdata_junction_candidates", {
      minBytes,
    }),
  preflightAppDataJunction: (sourcePath: string) =>
    invoke<MigrationPreflightResult>("preflight_appdata_junction", {
      sourcePath,
    }),
  startAppDataJunctionMigration: (
    sourcePath: string,
    scope: string,
    targetRoot: string
  ) =>
    invoke<JunctionMigrationRecord>("start_appdata_junction_migration", {
      sourcePath,
      scope,
      targetRoot,
    }),
  restoreAppDataJunction: (recordId: string) =>
    invoke<void>("restore_appdata_junction", { recordId }),
  recoverInterruptedJunction: (
    remnantPath: string,
    originalPath: string | null | undefined,
    kind: string
  ) =>
    invoke<string>("recover_interrupted_junction", {
      remnantPath,
      originalPath: originalPath ?? null,
      kind,
    }),
  setMigrationPaused: (paused: boolean) =>
    invoke<void>("set_migration_paused", { paused }),
  cancelMigration: () => invoke<void>("cancel_migration"),
  inspectDirectoryInsights: (parentDir: string) =>
    invoke<DirInsight[]>("inspect_directory_insights", { parentDir }),
  launchAppUninstaller: (appId: string) =>
    invoke<string>("launch_app_uninstaller", { appId }),
  getPersonalFoldersStatus: () =>
    invoke<PersonalFolderStatus[]>("get_personal_folders_status"),
  movePersonalFolder: (folderId: string, targetPath: string) =>
    invoke<PersonalFolderStatus>("move_personal_folder", {
      folderId,
      targetPath,
    }),
  restorePersonalFolder: (folderId: string) =>
    invoke<PersonalFolderStatus>("restore_personal_folder", { folderId }),

  // AI Smart Diagnose (BYOK, Read-Only Advisory)
  getAiConfig: () => invoke<AiProviderConfig>("get_ai_config"),
  saveAiConfig: (config: AiProviderConfig) =>
    invoke<AiProviderConfig>("save_ai_config", { config }),
  testAiConfig: (config: AiProviderConfig) =>
    invoke<string>("test_ai_config", { config }),
  prepareAiDiagnosisContext: (
    targetPath: string,
    knownBytes: number | undefined,
    knownFiles: number | undefined,
    locale: string
  ) =>
    invoke<DiagnosisContext>("prepare_ai_diagnosis_context", {
      targetPath,
      knownBytes: knownBytes ?? null,
      knownFiles: knownFiles ?? null,
      locale,
    }),
  runAiDiagnosis: (context: DiagnosisContext, locale: string) =>
    invoke<AiDiagnosisResult>("run_ai_diagnosis", { context, locale }),

  onScanProgress: (cb: (evt: ScanProgressEvent) => void): Promise<UnlistenFn> =>
    listen<ScanProgressEvent>("scan-progress", (e) => cb(e.payload)),
  onCleanupProgress: (
    cb: (evt: CleanupProgressEvent) => void
  ): Promise<UnlistenFn> =>
    listen<CleanupProgressEvent>("cleanup-progress", (e) => cb(e.payload)),
  onMigrationProgress: (
    cb: (evt: MigrationProgressEvent) => void
  ): Promise<UnlistenFn> =>
    listen<MigrationProgressEvent>("migration-progress", (e) => cb(e.payload)),
};
