export class MultiCoreConsoleRuntime {
  static tags = ["rust","nes","gba","arcade","libretro","netplay","sram","four-player"];
  static kind = "code-component";
  static domain = "code";
  static anchors = ["crates/qa-plugin-nes/src/console.rs","crates/qa-plugin-nes/src/libretro.rs","crates/qa-plugin-nes/src/netplay.rs","crates/qa-plugin-nes/src/saves.rs","crates/qa-plugin-nes/src/tests.rs"];
  static rules = ["ConsoleSystem / NesConsole 统一承载 FC、GBA 与街机 libretro 核心：核心路径由 LIBRETRO_CORE_ENV 提供，全局核心句柄由 GlobalLibretroLease 独占，帧数据经 convert_libretro_frame_to_rgba 转成 RGBA。","测试覆盖 GBA 头部检测与双库配置的组合扫描（gba_header_detection_dual_library_config_and_combined_scan），以及无扩展名 zip 与 file:// URI 的 ROM 加载（extensionless_zip_and_file_uri_roms_load_cleanly）。","电池供电 SRAM 在卸载与重启后仍保留（battery_backed_sram_persists_across_unload_and_restart），落盘由 flush_sram_if_dirty 负责，存档目录可用 NES_SAVES_DIR_ENV 覆盖。","联机房间由 NetplayRoomManager 分配座位（host_assign_seat / current_peer_seat），使用隔离的 ws_isolated_netplay 通道；1P~4P 的按键合并由 effective_pad_mask 完成。","测试覆盖街机 68000 RAM 下的自动朝向与镜像特殊技（arcade_68000_ram_auto_facing_and_mirrored_special_macros）以及连招宏按精确时序入队并跟踪朝向（easy_combo_macros_enqueue_exact_timings_and_track_facing_direction）。"];
  static summary = "qa-plugin-nes 用同一套控制台抽象运行 FC、GBA 与街机 libretro 核心，并支持 1P~4P 联机座位、电池供电 SRAM 持久化和街机连招宏。";
}