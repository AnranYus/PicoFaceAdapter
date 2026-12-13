use pico_engine::config::ProfileConfig;
use pico_engine::curve::sample_transfer;
use pico_ipc::convert::{
    build_channel_catalog, err_response, eye_tuning_from_proto, ok_empty_response, ok_response,
    profile_from_proto, profile_to_proto, region_from_proto, tuning_layer_from_proto,
};
use pico_ipc::proto;
use pico_osc::avatar_configs;
use tracing::warn;

use crate::state::{driver_status_to_proto, DaemonState, ShutdownRefused};
use crate::store::AppSettings;

fn profile_reply(res: anyhow::Result<ProfileConfig>) -> proto::Response {
    match res {
        Ok(p) => ok_response(proto::response::Payload::ProfileData(profile_to_proto(&p))),
        Err(e) => err_response("IO_ERROR", &e.to_string()),
    }
}

pub async fn dispatch_request(state: &DaemonState, req: proto::Request) -> proto::Response {
    use proto::request::Payload as P;
    let Some(payload) = req.payload else {
        return err_response("BAD_REQUEST", "empty request payload");
    };

    match payload {
        P::GetDaemonStatus(_) => ok_response(proto::response::Payload::DaemonStatus(
            state.build_status().await,
        )),
        P::GetChannelCatalog(_) => ok_response(proto::response::Payload::ChannelCatalog(
            build_channel_catalog(),
        )),
        P::SetTrackingEnabled(r) => {
            state.set_tracking_enabled(r.enabled).await;
            ok_empty_response()
        }

        P::ListProfiles(_) => handle_list_profiles(state).await,
        P::GetProfile(r) => handle_get_profile(state, &r.id).await,
        P::SaveProfile(r) => handle_save_profile(state, r).await,
        P::DeleteProfile(r) => handle_delete_profile(state, &r.id).await,
        P::SetActiveProfile(r) => handle_set_active_profile(state, &r.id).await,
        P::ImportProfileJson(r) => handle_import_profile(state, &r.json_content).await,
        P::ExportProfileJson(r) => handle_export_profile(state, &r.id).await,

        P::PatchTuningLayer(r) => handle_patch_tuning_layer(state, r).await,
        P::PatchEyeTuning(r) => handle_patch_eye_tuning(state, r).await,
        P::SetSymmetryLink(r) => handle_set_symmetry_link(state, r).await,

        P::ListAvatarBindings(_) => handle_list_avatar_bindings(state).await,
        P::SetAvatarBinding(r) => handle_set_avatar_binding(state, r).await,

        P::CalibrateGazeZero(r) => {
            if !state.metrics.read().await.native_eye_active {
                return err_response(
                    "NATIVE_EYE_INACTIVE",
                    "Gaze zero calibration needs native eye tracking (SteamVR via the proxy).",
                );
            }
            let ms = if r.sample_ms == 0 { 500 } else { r.sample_ms };
            state
                .pipeline
                .write()
                .await
                .eye_processor_mut()
                .start_gaze_zero_calibration(ms);
            ok_empty_response()
        }
        P::ResetGazeZero(_) => handle_reset_gaze_zero(state).await,
        P::PupilCalibration(r) => handle_pupil_calibration(state, r).await,

        P::GetAppSettings(_) => {
            let s = state.store.read().await.settings.to_proto();
            ok_response(proto::response::Payload::AppSettings(s))
        }
        P::SaveAppSettings(r) => handle_save_settings(state, r).await,
        P::GetOscDiagnostics(_) => handle_osc_diagnostics(state).await,
        P::DriverAction(r) => handle_driver_action(state, r).await,
        P::ShutdownDaemon(r) => handle_shutdown(state, r.force).await,
        P::SetTelemetrySubscription(_) => ok_empty_response(),
        P::PreviewTransferCurve(r) => handle_preview_transfer_curve(r),
    }
}

async fn handle_list_profiles(state: &DaemonState) -> proto::Response {
    let active_id = state.active_profile.read().await.id.clone();
    let st = state.store.read().await;
    let list = st
        .profiles
        .values()
        .map(|p| {
            let bound = st
                .avatars
                .bindings
                .values()
                .filter(|b| b.profile_id == p.id)
                .map(|b| b.avatar_id.clone())
                .collect();
            proto::ProfileSummary {
                id: p.id.clone(),
                name: p.name.clone(),
                is_active: p.id == active_id,
                bound_avatar_ids: bound,
            }
        })
        .collect();
    ok_response(proto::response::Payload::ProfileList(proto::ProfileList {
        profiles: list,
    }))
}

async fn handle_get_profile(state: &DaemonState, id: &str) -> proto::Response {
    let st = state.store.read().await;
    match st.profiles.get(id) {
        Some(p) => ok_response(proto::response::Payload::ProfileData(profile_to_proto(p))),
        None => err_response("NOT_FOUND", &format!("profile '{id}' not found")),
    }
}

async fn handle_save_profile(state: &DaemonState, req: proto::SaveProfileReq) -> proto::Response {
    let Some(pd) = req.profile else {
        return err_response("BAD_REQUEST", "missing profile");
    };
    let mut domain = profile_from_proto(&pd);
    domain.prune_inherited_layers();
    let saved = match state.store.write().await.save_profile(domain) {
        Ok(p) => p,
        Err(e) => return err_response("IO_ERROR", &e.to_string()),
    };
    if state.active_profile.read().await.id == saved.id {
        state.activate_profile(saved.clone()).await;
    }
    state
        .emit_state_changed(
            proto::StateChangeKind::StateChangeProfile,
            &format!("Saved profile '{}'", saved.name),
        )
        .await;
    ok_response(proto::response::Payload::ProfileData(profile_to_proto(
        &saved,
    )))
}

async fn handle_delete_profile(state: &DaemonState, id: &str) -> proto::Response {
    let active_id = state.active_profile.read().await.id.clone();
    if let Err(e) = state.store.write().await.delete_profile(id) {
        return err_response("DELETE_FAILED", &e.to_string());
    }
    if active_id == id {
        let def = state.store.read().await.profiles.get("default").cloned();
        if let Some(def) = def {
            state.activate_profile(def).await;
        }
    }
    state
        .emit_state_changed(
            proto::StateChangeKind::StateChangeProfile,
            "Profile deleted",
        )
        .await;
    ok_empty_response()
}

async fn handle_set_active_profile(state: &DaemonState, id: &str) -> proto::Response {
    let prof = state.store.read().await.profiles.get(id).cloned();
    match prof {
        Some(p) => {
            state.activate_profile(p.clone()).await;
            if let Err(e) = state.store.write().await.remember_active_profile(&p.id) {
                warn!("Failed to persist active profile choice: {e}");
            }
            state
                .emit_state_changed(
                    proto::StateChangeKind::StateChangeProfile,
                    &format!("Switched to profile '{}'", p.name),
                )
                .await;
            ok_response(proto::response::Payload::ProfileData(profile_to_proto(&p)))
        }
        None => err_response("NOT_FOUND", &format!("profile '{id}' not found")),
    }
}

async fn handle_import_profile(state: &DaemonState, json_content: &str) -> proto::Response {
    let saved = match state.store.write().await.import_profile_json(json_content) {
        Ok(p) => p,
        Err(e) => return err_response("INVALID_JSON", &e.to_string()),
    };
    state
        .emit_state_changed(
            proto::StateChangeKind::StateChangeProfile,
            &format!("Imported profile '{}'", saved.name),
        )
        .await;
    ok_response(proto::response::Payload::ProfileData(profile_to_proto(
        &saved,
    )))
}

async fn handle_export_profile(state: &DaemonState, id: &str) -> proto::Response {
    match state.store.read().await.export_profile_json(id) {
        Ok(json_content) => ok_response(proto::response::Payload::ExportProfileJson(
            proto::ExportProfileJsonResp { json_content },
        )),
        Err(e) => err_response("NOT_FOUND", &e.to_string()),
    }
}

async fn handle_patch_tuning_layer(
    state: &DaemonState,
    req: proto::PatchTuningLayerReq,
) -> proto::Response {
    let Some(layer_proto) = req.layer else {
        return err_response("BAD_REQUEST", "missing tuning layer");
    };
    let scope = proto::TuningScope::try_from(req.scope).unwrap_or(proto::TuningScope::Global);
    let layer = tuning_layer_from_proto(&layer_proto);
    let region = region_from_proto(req.region);
    let channel_id = req.channel_id;

    let res = state
        .mutate_active_profile(req.persist_to_disk, |prof| match scope {
            proto::TuningScope::Global => {
                let mut g = layer;
                g.override_enabled = true;
                prof.global_tuning = g;
            }
            proto::TuningScope::Region => {
                prof.set_region_tuning(region, layer);
            }
            proto::TuningScope::Channel => {
                prof.set_channel_tuning(channel_id, layer);
            }
        })
        .await;
    profile_reply(res)
}

async fn handle_patch_eye_tuning(
    state: &DaemonState,
    req: proto::PatchEyeTuningReq,
) -> proto::Response {
    let Some(eye_proto) = req.eye_tuning else {
        return err_response("BAD_REQUEST", "missing eye_tuning");
    };
    let eye_cfg = eye_tuning_from_proto(&eye_proto);
    let res = state
        .mutate_active_profile(req.persist_to_disk, |prof| {
            prof.eye_tuning = eye_cfg;
        })
        .await;
    profile_reply(res)
}

async fn handle_set_symmetry_link(
    state: &DaemonState,
    req: proto::SetSymmetryLinkReq,
) -> proto::Response {
    let res = state
        .mutate_active_profile(req.persist_to_disk, |prof| {
            prof.symmetry_link_enabled = req.enabled;
        })
        .await;
    profile_reply(res)
}

async fn handle_list_avatar_bindings(state: &DaemonState) -> proto::Response {
    let (bindings, recent_avatar_ids, allow_binary) = {
        let st = state.store.read().await;
        let bindings: Vec<proto::AvatarBinding> = st
            .avatars
            .bindings
            .values()
            .map(|b| proto::AvatarBinding {
                avatar_id: b.avatar_id.clone(),
                profile_id: b.profile_id.clone(),
                display_label: b.display_label.clone(),
            })
            .collect();
        let recent: Vec<String> = st.avatars.recent_avatar_ids.iter().cloned().collect();
        (bindings, recent, st.settings.osc_binary_bool_enabled)
    };
    let mut configs = tokio::task::spawn_blocking(move || {
        avatar_configs::vrchat_osc_dir()
            .map(|dir| avatar_configs::scan_avatar_configs(&dir, allow_binary))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    configs.sort_by_key(|c| {
        recent_avatar_ids
            .iter()
            .position(|id| id == &c.id)
            .unwrap_or(usize::MAX)
    });
    let known_avatars = configs
        .into_iter()
        .map(|c| proto::KnownAvatar {
            id: c.id,
            name: c.name,
            face_param_count: c.face_param_count,
        })
        .collect();
    ok_response(proto::response::Payload::AvatarBindingList(
        proto::AvatarBindingList {
            bindings,
            recent_avatar_ids,
            known_avatars,
        },
    ))
}

async fn handle_set_avatar_binding(
    state: &DaemonState,
    req: proto::SetAvatarBindingReq,
) -> proto::Response {
    if req.avatar_id.is_empty() {
        return err_response("BAD_REQUEST", "missing avatar_id");
    }
    let mut store = state.store.write().await;
    if !req.profile_id.is_empty() && !store.profiles.contains_key(&req.profile_id) {
        return err_response(
            "NOT_FOUND",
            &format!("profile '{}' not found", req.profile_id),
        );
    }
    match store.set_avatar_binding(req.avatar_id, req.profile_id, req.display_label) {
        Ok(()) => ok_empty_response(),
        Err(e) => err_response("IO_ERROR", &e.to_string()),
    }
}

fn handle_preview_transfer_curve(req: proto::PreviewTransferCurveReq) -> proto::Response {
    let Some(layer) = req.layer else {
        return err_response("BAD_REQUEST", "missing tuning layer");
    };
    let samples = if req.samples == 0 {
        64
    } else {
        req.samples.clamp(2, 512)
    } as usize;
    let tuning = tuning_layer_from_proto(&layer).effective(req.bipolar);
    let (input, output) = sample_transfer(&tuning, req.bipolar, samples)
        .into_iter()
        .unzip();
    ok_response(proto::response::Payload::TransferCurve(
        proto::TransferCurve { input, output },
    ))
}

async fn handle_reset_gaze_zero(state: &DaemonState) -> proto::Response {
    let res = state
        .mutate_active_profile(true, |p| {
            p.eye_tuning.zero_yaw_offset_rad = 0.0;
            p.eye_tuning.zero_pitch_offset_rad = 0.0;
        })
        .await;
    profile_reply(res)
}

async fn handle_pupil_calibration(
    state: &DaemonState,
    req: proto::PupilCalibrationReq,
) -> proto::Response {
    let op = proto::PupilCalibrationOp::try_from(req.op)
        .unwrap_or(proto::PupilCalibrationOp::PupilCalResetAuto);
    match op {
        proto::PupilCalibrationOp::PupilCalResetAuto => {
            state
                .pipeline
                .write()
                .await
                .eye_processor_mut()
                .reset_pupil_auto_calibration();
            ok_empty_response()
        }
        proto::PupilCalibrationOp::PupilCalSetMinNow
        | proto::PupilCalibrationOp::PupilCalSetMaxNow => {
            let mm = state
                .pipeline
                .read()
                .await
                .eye_processor()
                .last_valid_pupil_mm();
            let set_min = op == proto::PupilCalibrationOp::PupilCalSetMinNow;
            let (cur_min, cur_max) = {
                let p = state.active_profile.read().await;
                (
                    p.eye_tuning.pupil_manual_min_mm,
                    p.eye_tuning.pupil_manual_max_mm,
                )
            };
            const MIN_SPAN_MM: f32 = 0.1;
            if (set_min && mm > cur_max - MIN_SPAN_MM) || (!set_min && mm < cur_min + MIN_SPAN_MM) {
                return err_response(
                    "INVALID_RANGE",
                    &format!(
                        "Current pupil {mm:.2} mm would invert the manual range ({cur_min:.2}..{cur_max:.2} mm)"
                    ),
                );
            }
            let res = state
                .mutate_active_profile(true, |p| {
                    if set_min {
                        p.eye_tuning.pupil_manual_min_mm = mm;
                    } else {
                        p.eye_tuning.pupil_manual_max_mm = mm;
                    }
                })
                .await;
            profile_reply(res)
        }
    }
}

async fn handle_save_settings(
    state: &DaemonState,
    req: proto::SaveAppSettingsReq,
) -> proto::Response {
    let Some(sd) = req.settings else {
        return err_response("BAD_REQUEST", "missing settings");
    };
    let settings = AppSettings::from_proto(&sd);
    let autostart = {
        let mut st = state.store.write().await;
        if let Err(e) = st.save_settings(settings.clone()) {
            return err_response("IO_ERROR", &e.to_string());
        }
        st.apply_autostart()
    };
    let prof = state.active_profile.read().await.clone();
    state
        .osc
        .update_config(DaemonState::build_osc_config(&settings, &prof))
        .await;
    if let Err(e) = autostart {
        warn!("Updating login autostart failed: {e:#}");
        return err_response(
            "AUTOSTART_FAILED",
            &format!("Settings were saved, but updating login autostart failed: {e:#}"),
        );
    }
    ok_response(proto::response::Payload::AppSettings(settings.to_proto()))
}

async fn handle_osc_diagnostics(state: &DaemonState) -> proto::Response {
    let d = state.osc.diagnostics().await;
    let matched_params = d
        .matched_params
        .into_iter()
        .map(|p| proto::MatchedOscParamInfo {
            ue_name: p.ue_name.clone(),
            osc_prefix: p.osc_prefix.clone(),
            is_binary_bool: p.is_binary_bool(),
            bit_width: p.bit_width(),
            has_negative: p.has_negative(),
        })
        .collect();
    ok_response(proto::response::Payload::OscDiagnostics(
        proto::OscDiagnostics {
            oscquery_running: d.oscquery_running,
            local_osc_port: d.local_osc_port as u32,
            local_oscquery_port: d.local_oscquery_port as u32,
            vrchat_discovered: d.vrchat_discovered,
            vrchat_osc_host: d.vrchat_osc_host,
            vrchat_osc_port: d.vrchat_osc_port as u32,
            current_avatar_id: d.current_avatar_id,
            bundles_sent_total: d.bundles_sent_total,
            messages_sent_total: d.messages_sent_total,
            matched_params,
        },
    ))
}

async fn handle_driver_action(state: &DaemonState, req: proto::DriverActionReq) -> proto::Response {
    let kind = proto::DriverActionKind::try_from(req.action)
        .unwrap_or(proto::DriverActionKind::DriverCheck);
    let res = match kind {
        proto::DriverActionKind::DriverCheck => state.driver_mgr.check(),
        proto::DriverActionKind::DriverInstall => state.driver_mgr.install(),
        proto::DriverActionKind::DriverUninstall => state.driver_mgr.uninstall(),
    };
    match res {
        Ok(st) => {
            state
                .emit_state_changed(proto::StateChangeKind::StateChangeDriver, &st.detail)
                .await;
            ok_response(proto::response::Payload::DriverStatus(
                driver_status_to_proto(st),
            ))
        }
        Err(e) => err_response("DRIVER_ERROR", &e.to_string()),
    }
}

async fn handle_shutdown(state: &DaemonState, force: bool) -> proto::Response {
    match state.request_shutdown(force).await {
        Ok(()) => ok_empty_response(),
        Err(ShutdownRefused::SteamVrActive) => err_response(
            "STEAMVR_ACTIVE",
            "SteamVR is currently connected through the proxy pipe. Pass force=true to exit anyway.",
        ),
    }
}
