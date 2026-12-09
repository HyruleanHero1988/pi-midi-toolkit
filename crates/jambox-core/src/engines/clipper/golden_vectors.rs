//! Golden-vector characterization for Clipper engines that previously only had synth bench tests.

use super::{
    acid::{acid_note_on, acid_render_block, ACID_PRESETS},
    digital::{digital_note_on, digital_render_block, DIGITAL_PRESETS},
    drawbar::{drawbar_block, drawbar_note_on, drawbar_render_block, DRAWBAR_PRESETS, DrawbarTrkState, DrawbarVoiceState},
    fm6::{fm6_block, fm6_note_on, fm6_render_block, Fm6PartState},
    formant::{formant_note_on, formant_render_block, FORMANT_PRESETS},
    fmx::{fmx_note_on, fmx_render_block},
    grain::{grain_block, grain_note_on, grain_render_block, GrainArena},
    juno::{juno_note_on, juno_render_block, JUNO_PRESETS},
    macro_osc::{macro_block, macro_note_on, macro_render_block, MACRO_PRESETS},
    phase::{phase_note_on, phase_render_block, PHASE_PRESETS},
    q15::{acid_block_k, CLIPPER_CTL, FM_SVF},
    sample::{sample_note_on, sample_render_block},
    synth::{
        AcidVoiceState, DigitalVoiceState, Fm6VoiceState, FormantVoiceState, FmxVoiceState,
        GrainVoiceState, JunoVoiceState, MacroSharedState, MacroVoiceState, PhaseVoiceState,
        SampleVoiceState, TerrainVoiceState, TrioVoiceState, VectorVoiceState, VpsVoiceState,
        WaveVoiceState, WseqVoiceState,
    },
    terrain::{terrain_note_on, terrain_render_block, TERRAIN_PRESETS},
    trio::{trio_note_on, trio_render_block, TRIO_PRESETS},
    vector::{vector_note_on, vector_render_block_model, VECTOR_PRESETS},
    vps::{vps_note_on, vps_render_block, VPS_PRESETS},
    wave::{wave_note_on, wave_render_block_model, WAVE_PRESETS},
    wseq::{wseq_note_on, wseq_render_block, WSEQ_PRESETS},
};

fn assert_bits16(out: &[f32; 16], want: [u32; 16], engine: &str) {
    for (i, (s, w)) in out.iter().zip(want).enumerate() {
        assert_eq!(s.to_bits(), w, "{engine} sample {i}");
    }
}

#[test]
fn acid_block_k_golden() {
    assert_eq!(acid_block_k(0), 24060);
    assert_eq!(acid_block_k(30), 53278);
    assert_eq!(acid_block_k(55), 61973);
    assert_eq!(acid_block_k(127), 65440);
}

#[test]
fn acid_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = AcidVoiceState::default(); let p = ACID_PRESETS[0].1; acid_note_on(&mut v, 127, true); acid_render_block(&mut v, &p, 36.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [0, 3131047936, 3156148224, 3172728832, 3184443392, 3193262080, 3199797248, 3205354496, 3209043968, 3212888064, 3214812160, 3216603648, 3218164736, 3219416064, 3220287488, 3220729344], "acid");
}

#[test]
fn digital_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = DigitalVoiceState::default(); let p = DIGITAL_PRESETS[0].1; digital_note_on(&mut v, 100); digital_render_block(&mut v, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [0, 1053337600, 1053683712, 1054108672, 1057499136, 1053256704, 991952896, 3183988736, 3177013248, 3173851136, 1046872064, 1059646976, 1059868160, 1057596928, 1058692096, 1060799488], "digital");
}


#[test]
fn phase_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = PhaseVoiceState::default(); let p = PHASE_PRESETS[0].1; phase_note_on(&mut v); phase_render_block(&mut v, &p, 60.0, 44100.0, 1.0, 1.0, &mut out);
    assert_bits16(&out, [3211218944, 3210729472, 3209844736, 3208593408, 3207008256, 3205127168, 3201550336, 3196905472, 3187875840, 1018953728, 1043521536, 1051041792, 1055815680, 1058613248, 1060627456, 1062363136], "phase");
}

#[test]
fn formant_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = FormantVoiceState::default(); let mut nz = 0x2468_ACE0i32; let p = FORMANT_PRESETS[0].1; formant_note_on(&mut v, &mut nz, 100, true); formant_render_block(&mut v, &mut nz, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [0, 3095396352, 3095396352, 0, 0, 947912704, 966787072, 975175680, 984088576, 991166464, 997195776, 1002307584, 1007681536, 1012006912, 1016496128, 1020461056], "formant");
}

#[test]
fn drawbar_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut trk = DrawbarTrkState::default(); let mut v = DrawbarVoiceState::default(); let p = DRAWBAR_PRESETS[0].1; drawbar_block(&mut trk, &p, 44100.0, CLIPPER_CTL as usize); drawbar_note_on(&mut v, 0, false); let mut acc = [0i32; CLIPPER_CTL as usize]; drawbar_render_block(&mut v, &trk, 60.0, 44100.0, 1.0, &mut acc, &mut out);
    assert_bits16(&out, [1031192576, 3153592320, 3147694080, 1037369344, 1029259264, 1042010112, 1032093696, 1042685952, 1043398656, 1041350656, 1041039360, 1046306816, 1048555520, 1049180160, 1048027136, 1047920640], "drawbar");
}

#[test]
fn trio_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = TrioVoiceState::default(); let p = TRIO_PRESETS[0].1; trio_note_on(&mut v); trio_render_block(&mut v, &p, 36.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [0, 3149266944, 3168468992, 3179757568, 3186868224, 3191500800, 3196125184, 3198607360, 3201144832, 3203676160, 3205300224, 3206488064, 3207610368, 3208653824, 3209612288, 3210482688], "trio");
}

#[test]
fn wave_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = WaveVoiceState::default(); let p = WAVE_PRESETS[0].1; wave_note_on(&mut v, true); wave_render_block_model(&mut v, &p, 60.0, 44100.0, 1.0, FM_SVF, &mut out);
    assert_bits16(&out, [0, 997982208, 1016332288, 1026326528, 1032953856, 1037090816, 1040744448, 1042857984, 1044971520, 1047076864, 1048875008, 1049929728, 1050984448, 1052041216, 1053093888, 1054146560], "wave");
}

#[test]
fn juno_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = JunoVoiceState::default(); let p = JUNO_PRESETS[0].1; juno_note_on(&mut v, 60, true); juno_render_block(&mut v, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [0, 3107979264, 3140485120, 3158638592, 3171434496, 3180208128, 3187048448, 3191615488, 3196254208, 3198814208, 3201370112, 3203799040, 3205228544, 3206184960, 3206975488, 3207588864], "juno");
}

#[test]
fn vps_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = VpsVoiceState::default(); let p = VPS_PRESETS[0].1; vps_note_on(&mut v, true); vps_render_block(&mut v, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [3196639232, 3211598848, 3216572928, 3217133568, 3215261184, 3211316224, 3202816000, 1023492096, 1056747520, 1063560192, 1066999808, 1068540928, 1068995584, 1068393984, 1066869248, 1063936000], "vps");
}

#[test]
fn terrain_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = TerrainVoiceState::default(); let p = TERRAIN_PRESETS[0].1; terrain_note_on(&mut v, 60, true); terrain_render_block(&mut v, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [1040445440, 1055883264, 1061984256, 1065032704, 1065960448, 1066377728, 1066640384, 1066828800, 1066979328, 1067107840, 1067218944, 1067314688, 1067396608, 1067465728, 1067518976, 1067549696], "terrain");
}

#[test]
fn macro_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut sh = MacroSharedState::default(); macro_block(&mut sh); let mut v = MacroVoiceState::default(); let p = MACRO_PRESETS[0].1; macro_note_on(&mut v, p[0], true); macro_render_block(&mut v, &sh, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [3181182976, 3199758336, 3209717760, 3215028224, 3217843200, 3219642368, 3220621312, 3221024768, 3221057536, 3220865024, 3220545536, 3220158464, 3219736576, 3219300352, 3218857984, 3218398208], "macro");
}

#[test]
fn vector_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = VectorVoiceState::default(); let p = VECTOR_PRESETS[0].1; vector_note_on(&mut v, 48, true); vector_render_block_model(&mut v, &p, 48.0, 44100.0, 1.0, FM_SVF, &mut out);
    assert_bits16(&out, [0, 1012400128, 1032708096, 1044197376, 1051975680, 1057822720, 1061414912, 1064972288, 1066814464, 1068255232, 1069427712, 1070297600, 1070855680, 1071117824, 1071113216, 1070879232], "vector");
}

#[test]
fn wseq_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = WseqVoiceState::default(); let p = WSEQ_PRESETS[0].1; wseq_note_on(&mut v, &p, 60, true); wseq_render_block(&mut v, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [0, 1041874944, 1059299328, 1067833856, 1071967232, 1073781504, 1074031360, 1074028032, 1073953280, 1073858048, 1073758720, 1073581568, 1073386496, 1073187840, 1072987136, 1072786432], "wseq");
}

#[test]
fn grain_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut arena = GrainArena::default(); let mut v = GrainVoiceState::default(); let p = [0u8, 85, 96, 92, 0, 30, 8, 96]; grain_note_on(&mut arena, &mut v, &p, 60, 0, true); grain_block(&mut arena, &p); grain_render_block(&mut arena, &mut v, &p, 60.0, 44100.0, 1.0, 1, true, &mut out);
    assert_bits16(&out, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], "grain");
}

#[test]
fn sample_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = SampleVoiceState::default(); let p = [0u8, 0, 0, 1, 108, 0, 0, 0]; sample_note_on(&mut v, &p, 60, true); sample_render_block(&mut v, &p, 60.0, 44100.0, 1.0, &mut out);
    assert_bits16(&out, [0, 0, 3107979264, 3116367872, 3123707904, 3131047936, 3136290816, 3141533696, 3146121216, 3146776576, 3145859072, 3142057984, 3126853632, 985661440, 1002700800, 1010106368], "sample");
}

#[test]
fn fmx_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut v = FmxVoiceState::default(); let p = [0u8, 0, 64, 64, 64, 0, 64, 64]; fmx_note_on(&mut v, &p, true); fmx_render_block(&mut v, &p, 60.0, 44100.0, 1.0, true, &mut out);
    assert_bits16(&out, [0, 997195776, 1016332288, 1026670592, 1033347072, 1036886016, 1038712832, 1038540800, 1037688832, 1039015936, 1043169280, 1049802752, 1055870976, 1059944448, 1063138304, 1065433600], "fmx");
}

#[test]
fn fm6_render_block_golden() {
    let mut out = [0.0f32; 16];
    let mut part = Fm6PartState::default(); let mut v = Fm6VoiceState::default(); let p = [0u8, 0, 64, 64, 64, 64, 0, 0]; fm6_note_on(&mut part, &mut v, &p, 60, 100, true); fm6_block(&mut part, &p); fm6_render_block(&part, &mut v, &p, 60.0, 44100.0, 1.0, true, &mut out);
    assert_bits16(&out, [0, 984612864, 999030784, 1007550464, 1013186560, 1016954880, 1019510784, 1021837312, 1023868928, 1025703936, 1028653056, 1032454144, 1035403264, 1038729216, 1041063936, 1042460672], "fm6");
}
