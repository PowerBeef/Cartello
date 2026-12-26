fn main() {
    assert_eq!(
        std::env::var("TARGET").unwrap(),
        "aarch64-apple-darwin",
        "Cartello requires Apple silicon and macOS 27 or newer"
    );
    println!("cargo::rerun-if-changed=parallel-rdp");
    println!("cargo::rerun-if-changed=src/compat");
    let mut simd_build = cc::Build::new();
    let mut volk_build = cc::Build::new();
    volk_build
        .std("c17")
        .include("parallel-rdp/parallel-rdp-standalone/vulkan-headers/include")
        .file("parallel-rdp/parallel-rdp-standalone/volk/volk.c");
    let mut rdp_build = cc::Build::new();
    rdp_build
        .cpp(true)
        .std("c++20")
        .flag("-Wno-unused-parameter")
        .flag("-Wno-missing-field-initializers")
        .flag("-Wno-unused-function")
        .file("parallel-rdp/parallel-rdp-standalone/parallel-rdp/command_ring.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/parallel-rdp/rdp_dump_write.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/breadcrumbs.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/buffer.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/buffer_pool.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/command_buffer.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/command_pool.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/context.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/cookie.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/descriptor_set.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/device.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/event_manager.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/fence.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/fence_manager.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/image.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/indirect_layout.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/pipeline_cache.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/pipeline_event.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/query_pool.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/render_pass.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/rtas.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/sampler.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/semaphore.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/semaphore_manager.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/shader.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/texture/texture_format.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/wsi.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/vulkan/wsi_pacer.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/arena_allocator.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/logging.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/thread_id.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/aligned_alloc.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/timer.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/timeline_trace_file.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/environment.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/thread_name.cpp")
        .file("parallel-rdp/parallel-rdp-standalone/util/slab_allocator.cpp")
        .file("parallel-rdp/interface.cpp")
        .file("parallel-rdp/wsi_platform.cpp")
        .include("parallel-rdp/parallel-rdp-standalone/parallel-rdp")
        .include("parallel-rdp/parallel-rdp-standalone/volk")
        .include("parallel-rdp/parallel-rdp-standalone/vulkan")
        .include("parallel-rdp/parallel-rdp-standalone/vulkan-headers/include")
        .include("parallel-rdp/parallel-rdp-standalone/util")
        .include(
            std::path::PathBuf::from(std::env::var("DEP_SDL3_OUT_DIR").unwrap()).join("include"),
        )
        .include(
            std::path::PathBuf::from(std::env::var("DEP_SDL3_TTF_OUT_DIR").unwrap())
                .join("include"),
        );

    #[cfg(feature = "achievements")]
    rdp_build.define("CARTELLO_ACHIEVEMENTS", None);
    // The three users include "shaders/slangmosh.hpp" relative to their
    // source files. Stage them together, leaving the vendored renderer unchanged.
    let rdp = std::path::Path::new("parallel-rdp/parallel-rdp-standalone/parallel-rdp");
    println!("cargo:rerun-if-env-changed=CARTELLO_PROFILE_BUILD");
    let out_path = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let profile = std::env::var("CARTELLO_PROFILE_BUILD").as_deref() == Ok("1");
    println!("cargo:rustc-check-cfg=cfg(cartello_profile)");
    if profile {
        println!("cargo:rustc-cfg=cartello_profile");
    }
    let staged = &out_path;
    let allocator = rdp.parent().unwrap().join("vulkan/memory_allocator.cpp");
    {
        if std::env::var_os("CARGO_FEATURE_INTERNAL_MOLTENVK").is_some() {
            rdp_build.define("CARTELLO_INTERNAL_MOLTENVK", None);
        }
        if profile {
            rdp_build.define("CARTELLO_PROFILE", None).debug(true);
        }
        // Keep Granite pinned. Fail the build on an ambiguous hook after a renderer update.
        let mut source = std::fs::read_to_string(&allocator).unwrap();
        let init = "allocators.back()->set_global_allocator(this, i);";
        let lean = "mem_req.memoryRequirements.size >= 2 * 1024 * 1024 && device->get_context_options().lean_memory_mode";
        for (needle, suffix) in [
            (
                init,
                "\n\t\tAppleAllocator::configure(*allocators.back(), *device);",
            ),
            (
                lean,
                " && !AppleAllocator::pool_image(*device, mode, mem_req.memoryRequirements.size)",
            ),
        ] {
            assert_eq!(
                source.matches(needle).count(),
                1,
                "Review Granite's image allocation policy"
            );
            source = source.replace(needle, &format!("{needle}{suffix}"));
        }
        let patched = staged.join("memory_allocator.cpp");
        std::fs::write(
            &patched,
            format!("#include \"apple_allocator.hpp\"\n{source}"),
        )
        .unwrap();
        rdp_build.include("parallel-rdp").file(patched);
    }
    {
        println!("cargo:rerun-if-changed=macOS/Dependencies/shaders.py");
        let status = std::process::Command::new("python3")
            .args(["macOS/Dependencies/shaders.py", "--out"])
            .arg(staged.join("shaders"))
            .status()
            .expect("Native shader preparation needs python3");
        assert!(status.success(), "Failed to prepare native shaders");
    }
    println!("cargo:rerun-if-env-changed=CARTELLO_TRIAL_UNORM");
    println!("cargo:rerun-if-changed=macOS/Tools/index_cpp.py");
    let trial = profile && std::env::var("CARTELLO_TRIAL_UNORM").as_deref() == Ok("1");
    for unit in ["rdp_device.cpp", "rdp_renderer.cpp", "video_interface.cpp"] {
        let mut source = std::fs::read_to_string(rdp.join(unit)).unwrap();
        if unit == "rdp_renderer.cpp" {
            // Hook only the staged copy. Review specialization keys if the
            // embedded bank or its renderer changes.
            let bank = "#include \"shaders/slangmosh.hpp\"";
            let bind = "shader_bank = bank;";
            assert_eq!(source.matches(bank).count(), 1);
            assert_eq!(source.matches(bind).count(), 1);
            source = source
                .replace(bank, &format!("{bank}\n#include \"apple_pipelines.hpp\""))
                .replace(
                    bind,
                    &format!(
                        "{bind}
    if (bank && pipeline_worker && caps.upscaling)
        ApplePipelines::prepare(*device, *bank, caps, uint32_t(rdram_size), is_host_coherent, *pipeline_worker);"
                    ),
                );
        }
        if trial && unit == "video_interface.cpp" {
            // Cartello samples the UNORM view. Measure the cost of producing
            // unused mutable views without touching the pinned renderer.
            let mutable = "rt_info.misc = Vulkan::IMAGE_MISC_MUTABLE_SRGB_BIT;";
            assert_eq!(source.matches(mutable).count(), 3, "Review VI view usage");
            source = source.replace(mutable, "rt_info.misc = 0;");
        }
        std::fs::write(staged.join(unit), source).unwrap();
        rdp_build.file(staged.join(unit));
    }
    let opt_flag = "-march=armv8.4-a";
    volk_build.flag(opt_flag);
    rdp_build.flag(opt_flag);
    simd_build.flag(opt_flag);

    {
        let output = std::process::Command::new("clang")
            .args(["--print-runtime-dir"])
            .output()
            .unwrap();

        let runtime_dir = String::from_utf8_lossy(&output.stdout).trim().to_string();

        println!("cargo:rustc-link-search=native={}", runtime_dir);
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }

    volk_build.flag("-flto=thin");
    rdp_build.flag("-flto=thin");
    simd_build.flag("-flto=thin");

    if profile {
        let compiler = rdp_build.get_compiler();
        let status = std::process::Command::new("python3")
            .arg("macOS/Tools/index_cpp.py")
            .arg(compiler.path())
            .args(compiler.args())
            .arg("--sources")
            .args(rdp_build.get_files())
            .status()
            .expect("Failed to write the profile compilation database");
        assert!(status.success());
    }
    println!("cargo:rustc-check-cfg=cfg(cartello_native)");
    println!("cargo:rustc-check-cfg=cfg(cartello_probe)");
    println!("cargo:rerun-if-env-changed=CARTELLO_NATIVE_BUILD");
    if cfg!(feature = "native-lab") && std::env::var("CARTELLO_NATIVE_BUILD").as_deref() == Ok("1")
    {
        println!("cargo::rerun-if-changed=macOS/Native");
        cc::Build::new()
            .file("macOS/Native/execution.c")
            .define("CARTELLO_MACHINE", None)
            .compile("cartello_machine");
        cc::Build::new()
            .cpp(true)
            .std("c++20")
            .flag("-fobjc-arc")
            .flag("-xobjective-c++")
            .file("macOS/Native/probe.m")
            .define("CARTELLO_SERVICE", None)
            .define("CARTELLO_PLAYER_SERVICE", None)
            .file("macOS/Native/Metal.mm")
            .compile("cartello_metal");
        println!("cargo:rustc-link-lib=framework=Metal");
        println!("cargo:rustc-link-lib=framework=Foundation");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=QuartzCore");
    } else {
        volk_build.compile("volk");
        rdp_build.compile("parallel-rdp");
    }

    #[cfg(feature = "achievements")]
    build_achievements(&out_path, opt_flag);

    let parallel_bindings = bindgen::Builder::default()
        .header("parallel-rdp/interface.hpp")
        .allowlist_function("rdp_init")
        .allowlist_function("rdp_close")
        .allowlist_function("rdp_set_vi_register")
        .allowlist_function("rdp_update_screen")
        .allowlist_function("rdp_render_frame")
        .allowlist_function("rdp_process_commands")
        .allowlist_function("rdp_translate_busy_until")
        .allowlist_function("rdp_onscreen_message")
        .allowlist_function("rdp_check_callback")
        .allowlist_function("rdp_peek_callback")
        .allowlist_function("rdp_capture")
        .allowlist_function("rdp_check_rdram")
        .allowlist_function("rdp_state_size")
        .allowlist_function("rdp_save_state")
        .allowlist_function("rdp_load_state")
        .allowlist_function("rdp_idle")
        .allowlist_function("rdp_set_fps")
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .generate()
        .expect("Unable to generate bindings");

    parallel_bindings
        .write_to_file(out_path.join("parallel_bindings.rs"))
        .expect("Couldn't write bindings!");

    {
        let simd_bindings = bindgen::Builder::default()
            .header("src/compat/sse2neon/sse2neon.h")
            .allowlist_function("_mm_setzero_si128")
            .allowlist_function("_mm_set_epi8")
            .allowlist_function("_mm_movemask_epi8")
            .allowlist_function("_mm_shuffle_epi8")
            .allowlist_function("_mm_packs_epi16")
            .allowlist_function("_mm_set_epi16")
            .allowlist_function("_mm_cmpeq_epi8")
            .allowlist_function("_mm_and_si128")
            .allowlist_function("_mm_set1_epi8")
            .allowlist_function("_mm_mullo_epi16")
            .allowlist_function("_mm_cmpeq_epi16")
            .allowlist_function("_mm_add_epi16")
            .allowlist_function("_mm_slli_epi16")
            .allowlist_function("_mm_mulhi_epi16")
            .allowlist_function("_mm_srai_epi16")
            .allowlist_function("_mm_andnot_si128")
            .allowlist_function("_mm_or_si128")
            .allowlist_function("_mm_mulhi_epu16")
            .allowlist_function("_mm_sub_epi16")
            .allowlist_function("_mm_unpacklo_epi16")
            .allowlist_function("_mm_unpackhi_epi16")
            .allowlist_function("_mm_packs_epi32")
            .allowlist_function("_mm_adds_epu16")
            .allowlist_function("_mm_cmpgt_epi16")
            .allowlist_function("_mm_blendv_epi8")
            .allowlist_function("_mm_min_epi16")
            .allowlist_function("_mm_max_epi16")
            .allowlist_function("_mm_subs_epi16")
            .allowlist_function("_mm_adds_epi16")
            .allowlist_function("_mm_xor_si128")
            .allowlist_function("_mm_cmplt_epi16")
            .allowlist_function("_mm_subs_epu16")
            .allowlist_function("_mm_set1_epi32")
            .allowlist_function("_mm_set1_epi16")
            .blocklist_type("__m128i")
            .blocklist_type("int64x2_t")
            .wrap_static_fns(true)
            .wrap_static_fns_path(out_path.join("simd_wrappers"))
            .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
            .generate()
            .expect("Unable to generate bindings");

        simd_bindings
            .write_to_file(out_path.join("simd_bindings.rs"))
            .expect("Couldn't write bindings!");

        simd_build
            .std("c17")
            .flag("-D_POSIX_C_SOURCE=200112L")
            .flag("-DSSE2NEON_SUPPRESS_WARNINGS")
            .file(out_path.join("simd_wrappers.c"))
            .include(".")
            .compile("simd");
    }
}

#[cfg(feature = "achievements")]
fn build_achievements(out_path: &std::path::Path, opt_flag: &str) {
    println!("cargo::rerun-if-changed=retroachievements");
    let mut retroachievements_build = cc::Build::new();
    retroachievements_build
        .flag("-Wno-unused-parameter")
        .include("retroachievements/rcheevos/include")
        .flag("-DRC_CLIENT_SUPPORTS_HASH")
        .file("retroachievements/rcheevos/src/rc_client.c")
        .file("retroachievements/rcheevos/src/rc_compat.c")
        .file("retroachievements/rcheevos/src/rc_util.c")
        .file("retroachievements/rcheevos/src/rcheevos/alloc.c")
        .file("retroachievements/rcheevos/src/rcheevos/condition.c")
        .file("retroachievements/rcheevos/src/rcheevos/condset.c")
        .file("retroachievements/rcheevos/src/rcheevos/consoleinfo.c")
        .file("retroachievements/rcheevos/src/rcheevos/format.c")
        .file("retroachievements/rcheevos/src/rcheevos/lboard.c")
        .file("retroachievements/rcheevos/src/rcheevos/memref.c")
        .file("retroachievements/rcheevos/src/rcheevos/operand.c")
        .file("retroachievements/rcheevos/src/rcheevos/richpresence.c")
        .file("retroachievements/rcheevos/src/rcheevos/runtime.c")
        .file("retroachievements/rcheevos/src/rcheevos/runtime_progress.c")
        .file("retroachievements/rcheevos/src/rcheevos/trigger.c")
        .file("retroachievements/rcheevos/src/rcheevos/value.c")
        .file("retroachievements/rcheevos/src/rapi/rc_api_common.c")
        .file("retroachievements/rcheevos/src/rapi/rc_api_info.c")
        .file("retroachievements/rcheevos/src/rapi/rc_api_runtime.c")
        .file("retroachievements/rcheevos/src/rapi/rc_api_user.c")
        .file("retroachievements/rcheevos/src/rhash/aes.c")
        .file("retroachievements/rcheevos/src/rhash/cdreader.c")
        .file("retroachievements/rcheevos/src/rhash/md5.c")
        .file("retroachievements/rcheevos/src/rhash/hash.c")
        .file("retroachievements/rcheevos/src/rhash/hash_disc.c")
        .file("retroachievements/rcheevos/src/rhash/hash_encrypted.c")
        .file("retroachievements/rcheevos/src/rhash/hash_rom.c")
        .file("retroachievements/rcheevos/src/rhash/hash_zip.c")
        .file("retroachievements/retroachievements.c");

    retroachievements_build
        .flag(opt_flag)
        .flag("-flto=thin")
        .compile("retroachievements");
    let retroachievements_builder = bindgen::Builder::default()
        .header("retroachievements/retroachievements.h")
        .allowlist_function("ra_init_client")
        .allowlist_function("ra_welcome")
        .allowlist_function("ra_shutdown_client")
        .allowlist_function("ra_get_hardcore")
        .allowlist_function("ra_load_game")
        .allowlist_function("ra_unload_game")
        .allowlist_function("ra_set_rdram")
        .allowlist_function("ra_do_frame")
        .allowlist_function("ra_do_idle")
        .allowlist_function("ra_http_callback")
        .allowlist_function("ra_login_token_user")
        .allowlist_function("ra_state_size")
        .allowlist_function("ra_save_state")
        .allowlist_function("ra_load_state")
        .allowlist_function("ra_get_rich_presence");

    let retroachievements_bindings = retroachievements_builder
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .generate()
        .expect("Unable to generate bindings");

    retroachievements_bindings
        .write_to_file(out_path.join("retroachievements_bindings.rs"))
        .expect("Couldn't write bindings!");
}
