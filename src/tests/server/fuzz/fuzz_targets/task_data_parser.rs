#![no_main]

//! `task.json`.

mod common;

use argani_core::home::{TaskCode, TaskData};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let folder = common::scratch("task_data_parser");
    common::write(&folder.join("task.json"), data);
    let task = TaskCode::parse("WEB-1").expect("the fixed code is valid");
    common::repeatable(|| TaskData::read(folder, &task));
});
