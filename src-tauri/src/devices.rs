//! Énumération des périphériques audio Windows et choix du micro par défaut.
use serde::Serialize;
use windows::core::{interface, Interface, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Device {
    pub id: String,
    /// Nom complet, tel que Discord et les jeux l'affichent.
    pub name: String,
    /// Nom du matériel seul.
    pub hardware: String,
    pub default: bool,
    /// Câble audio virtuel : ce qu'on y joue ressort côté micro.
    pub cable: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Devices {
    pub inputs: Vec<Device>,
    pub outputs: Vec<Device>,
}

/// Par ordre de préférence.
const CABLES: [&str; 4] = ["VB-Audio Virtual Cable", "VB-Audio Cable", "Steam Streaming Microphone", "VB-Audio Voicemeeter"];

pub fn cable_rank(hw: &str) -> Option<usize> {
    CABLES.iter().position(|c| hw.contains(c))
}

pub fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}
pub fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
unsafe fn take(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}
fn prop(d: &IMMDevice, key: PROPERTYKEY) -> String {
    unsafe { d.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(&key)).map(|v| v.to_string()).unwrap_or_default() }
}
pub fn by_id(id: &str) -> windows::core::Result<IMMDevice> {
    let w: Vec<u16> = id.encode_utf16().chain([0]).collect();
    unsafe { enumerator()?.GetDevice(PCWSTR(w.as_ptr())) }
}
pub fn default_id(flow: EDataFlow) -> Option<String> {
    unsafe { enumerator().ok()?.GetDefaultAudioEndpoint(flow, eConsole).ok()?.GetId().ok().map(|p| take(p)) }
}

fn list(flow: EDataFlow) -> windows::core::Result<Vec<Device>> {
    let def = default_id(flow);
    let mut v = vec![];
    unsafe {
        let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        for i in 0..all.GetCount()? {
            let d = all.Item(i)?;
            let id = take(d.GetId()?);
            let hardware = prop(&d, PKEY_DeviceInterface_FriendlyName);
            v.push(Device {
                default: def.as_deref() == Some(&id),
                name: prop(&d, PKEY_Device_FriendlyName),
                cable: cable_rank(&hardware).is_some(),
                hardware,
                id,
            });
        }
    }
    Ok(v)
}

pub fn all() -> Devices {
    Devices { inputs: list(eCapture).unwrap_or_default(), outputs: list(eRender).unwrap_or_default() }
}

impl Devices {
    /// Meilleur câble virtuel : (sortie où écrire, micro que verront les applis).
    pub fn cable(&self, wanted: Option<&str>) -> Option<(Device, Option<Device>)> {
        let out = wanted
            .and_then(|w| self.outputs.iter().find(|d| d.id == w))
            .or_else(|| self.outputs.iter().filter(|d| d.cable).min_by_key(|d| cable_rank(&d.hardware)))?;
        let mic = self.inputs.iter().find(|d| d.hardware == out.hardware).cloned();
        Some((out.clone(), mic))
    }
    /// Micro réel à utiliser ; jamais un câble, sinon le son tournerait en boucle.
    pub fn microphone(&self, wanted: Option<&str>, previous: Option<&str>) -> Option<Device> {
        let find = |id: Option<&str>| id.and_then(|w| self.inputs.iter().find(|d| d.id == w && !d.cable));
        find(wanted)
            .or_else(|| self.inputs.iter().find(|d| d.default && !d.cable))
            .or_else(|| find(previous))
            .or_else(|| {
                let fake = ["Oculus", "Bigscreen", "Virtual", "What U Hear", "Stereo Mix", "numérique", "ligne"];
                self.inputs.iter().find(|d| !d.cable && !fake.iter().any(|f| d.name.contains(f)))
            })
            .or_else(|| self.inputs.iter().find(|d| !d.cable))
            .cloned()
    }
}

/// Met un câble virtuel à 0 dB, gain neutre. « 100 % » ne convient pas : sur le
/// micro de Steam, cela ajoute 30 dB et sature la voix.
pub fn unity_gain(id: &str) {
    unsafe {
        if let Ok(v) = by_id(id).and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)) {
            let (mut lo, mut hi, mut step) = (0.0, 0.0, 0.0);
            if v.GetVolumeRange(&mut lo, &mut hi, &mut step).is_ok() && lo <= hi {
                let _ = v.SetMasterVolumeLevel(0f32.clamp(lo, hi), std::ptr::null());
            }
            let _ = v.SetMute(false, std::ptr::null());
        }
    }
}

// Interface non documentée mais stable depuis Windows 7, utilisée par tous les
// sélecteurs de périphérique. Seule SetDefaultEndpoint nous intéresse.
#[allow(non_snake_case)]
mod policy {
use super::*;
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
pub unsafe trait IPolicyConfig: windows::core::IUnknown {
    unsafe fn r0(&self) -> HRESULT;
    unsafe fn r1(&self) -> HRESULT;
    unsafe fn r2(&self) -> HRESULT;
    unsafe fn r3(&self) -> HRESULT;
    unsafe fn r4(&self) -> HRESULT;
    unsafe fn r5(&self) -> HRESULT;
    unsafe fn r6(&self) -> HRESULT;
    unsafe fn r7(&self) -> HRESULT;
    unsafe fn r8(&self) -> HRESULT;
    unsafe fn r9(&self) -> HRESULT;
    pub unsafe fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
}
use policy::IPolicyConfig;

pub fn set_default_input(id: &str) -> windows::core::Result<()> {
    const CLSID: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    let w: Vec<u16> = id.encode_utf16().chain([0]).collect();
    unsafe {
        let p: IPolicyConfig = CoCreateInstance::<_, windows::core::IUnknown>(&CLSID, None, CLSCTX_ALL)?.cast()?;
        for role in [eConsole, eMultimedia, eCommunications] {
            p.SetDefaultEndpoint(PCWSTR(w.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}
