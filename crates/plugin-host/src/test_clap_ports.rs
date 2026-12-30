// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A CLAP plug-in built into the host for tests (`test:clap-ports`) whose audio is laid out
//! like a modular rack's: a main input and a main output of eight channels each,
//! and a stereo side input and output that are not main. It copies each input port to the
//! output port of the same index, channel by channel. `test:clap-mono` has mono main ports.
//!
//! Like such plug-ins it reads every channel of every port it declared, so it refuses a block
//! whose ports are not laid out as it said (an error, not a crash): a host must give each port
//! the channels the plug-in declared, whatever the engine's own layout.

use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts, PluginAudioPortsImpl,
};
use clack_plugin::prelude::*;

pub(crate) type Entry = SinglePluginEntry<TestPorts<8>>;
pub(crate) type MonoEntry = SinglePluginEntry<TestPorts<1>>;

pub(crate) struct TestPorts<const MAIN: u32>;

pub(crate) struct PortsShared;

impl PluginShared<'_> for PortsShared {}

impl<const MAIN: u32> PluginMainThread<'_, PortsShared> for TestPorts<MAIN> {}

impl<const MAIN: u32> Plugin for TestPorts<MAIN> {
    type AudioProcessor<'a> = Self;
    type Shared<'a> = PortsShared;
    type MainThread<'a> = Self;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&PortsShared>) {
        builder.register::<PluginAudioPorts>();
    }
}

impl<const MAIN: u32> DefaultPluginFactory for TestPorts<MAIN> {
    fn get_descriptor() -> PluginDescriptor {
        if MAIN == 1 {
            PluginDescriptor::new("org.suhina.test.mono", "Suhina Test Mono")
        } else {
            PluginDescriptor::new("org.suhina.test.ports", "Suhina Test Ports")
        }
    }

    fn new_shared(_host: HostSharedHandle<'_>) -> Result<PortsShared, PluginError> {
        Ok(PortsShared)
    }

    fn new_main_thread<'a>(_host: HostMainThreadHandle<'a>, _shared: &'a PortsShared) -> Result<Self, PluginError> {
        Ok(Self)
    }
}

impl<const MAIN: u32> TestPorts<MAIN> {
    /// Main and side channels, for inputs and outputs alike.
    const DECLARED: [u32; 2] = [MAIN, 2];
}

impl<const MAIN: u32> PluginAudioPortsImpl for TestPorts<MAIN> {
    fn count(&self, _is_input: bool) -> u32 {
        Self::DECLARED.len() as u32
    }

    fn get(&self, index: u32, is_input: bool, writer: &mut AudioPortInfoWriter) {
        let Some(&channel_count) = Self::DECLARED.get(index as usize) else { return };
        let main = index == 0;
        writer.set(&AudioPortInfo {
            id: ClapId::new(index),
            name: match (main, is_input) {
                (true, true) => b"Main In",
                (true, false) => b"Main Out",
                (false, true) => b"Side In",
                (false, false) => b"Side Out",
            },
            channel_count,
            flags: if main { AudioPortFlags::IS_MAIN } else { AudioPortFlags::empty() },
            port_type: match channel_count {
                1 => Some(AudioPortType::MONO),
                2 => Some(AudioPortType::STEREO),
                _ => None,
            },
            in_place_pair: None,
        });
    }
}

impl<'a, const MAIN: u32> PluginAudioProcessor<'a, PortsShared, TestPorts<MAIN>> for TestPorts<MAIN> {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main_thread: &TestPorts<MAIN>,
        _shared: &'a PortsShared,
        _config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(Self)
    }

    fn process(&mut self, _process: Process, mut audio: Audio, _events: Events) -> Result<ProcessStatus, PluginError> {
        let inputs = audio.input_ports_infos().map(|p| p.channel_count()).eq(Self::DECLARED);
        let outputs = audio.output_ports_infos().map(|p| p.channel_count()).eq(Self::DECLARED);
        if !inputs || !outputs {
            return Err(PluginError::Message("the ports are not laid out as declared"));
        }
        for mut pair in &mut audio {
            let Some(pairs) = pair.channels()?.into_f32() else { continue };
            for channel in pairs {
                match channel {
                    ChannelPair::InputOnly(_) => {}
                    ChannelPair::OutputOnly(out) => out.fill(0.0),
                    ChannelPair::InputOutput(input, out) => out.iter_mut().zip(input).for_each(|(o, i)| *o = *i),
                    ChannelPair::InPlace(_) => {}
                }
            }
        }
        Ok(ProcessStatus::Continue)
    }
}
