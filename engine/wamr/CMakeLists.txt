# Builds the fast interpreter of WAMR as a static library. `engine/build.rs`
# runs it, with the root of the source of WAMR in WAMR_ROOT_DIR.
cmake_minimum_required(VERSION 3.14)
project(sgleam_wamr C ASM)

set(CMAKE_C_STANDARD 99)
set(WAMR_BUILD_PLATFORM linux)
set(WAMR_BUILD_TARGET X86_64)

set(WAMR_BUILD_INTERP 1)
set(WAMR_BUILD_FAST_INTERP 1)
set(WAMR_BUILD_GC 1)
set(WAMR_BUILD_REF_TYPES 1)
set(WAMR_BUILD_EXCE_HANDLING 1)
set(WAMR_BUILD_TAIL_CALL 1)
# Only with it does a loop see wasm_runtime_terminate.
set(WAMR_BUILD_THREAD_MGR 1)
set(WAMR_BUILD_DUMP_CALL_STACK 1)
set(WAMR_BUILD_COPY_CALL_STACK 1)

set(WAMR_BUILD_AOT 0)
set(WAMR_BUILD_SIMD 0)
set(WAMR_BUILD_LIBC_BUILTIN 0)
set(WAMR_BUILD_LIBC_WASI 0)
# Both take signals that belong to sgleam.
set(WAMR_DISABLE_HW_BOUND_CHECK 1)
set(WAMR_DISABLE_WAKEUP_BLOCKING_OP 1)

include(${WAMR_ROOT_DIR}/build-scripts/runtime_lib.cmake)
add_library(wamr STATIC ${WAMR_RUNTIME_LIB_SOURCE})
# The stack that is left for a native function. The ones of sgleam are in Rust
# and take more than the 3 KiB that WAMR leaves.
target_compile_definitions(wamr PRIVATE WASM_STACK_GUARD_SIZE=65536)

# WAMR calls wasm_interp_create_call_stack when a call fails and its frames are
# still there. Here that call goes to a function of webassembly/wamr.rs, which
# keeps the functions of the first frames. thread_manager.c makes the call on
# the thread that interrupts, where the frames of the program can't be read.
set(WAMR_IWASM ${WAMR_ROOT_DIR}/core/iwasm)
foreach(source interpreter/wasm_interp_fast.c
               libraries/thread-mgr/thread_manager.c)
  if(NOT EXISTS ${WAMR_IWASM}/${source})
    message(FATAL_ERROR "${WAMR_IWASM}/${source} does not exist")
  endif()
endforeach()
set_source_files_properties(${WAMR_IWASM}/interpreter/wasm_interp_fast.c
  PROPERTIES COMPILE_DEFINITIONS
  wasm_interp_create_call_stack=sgleam_wamr_record_calls)
set_source_files_properties(${WAMR_IWASM}/libraries/thread-mgr/thread_manager.c
  PROPERTIES COMPILE_DEFINITIONS
  wasm_interp_create_call_stack=sgleam_wamr_record_nothing)
