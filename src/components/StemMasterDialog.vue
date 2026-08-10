<script setup>
import { ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useMastering } from "../composables/useMastering.js";
import { useToast } from "../composables/useToast.js";

const props = defineProps({
  visible: Boolean,
  presets: Array,
  backends: Array,
  config: Object,
});

const emit = defineEmits(["close"]);
const { state } = useMastering();
const { showToast } = useToast();

const stems = ref([]); // [{ path, name }]
const applyAiEq = ref(true);
const selectedBackend = ref("auto");
const selectedPreset = ref("streaming");
const selectedProvider = ref("ollama");
const selectedLmStudioModel = ref("");
const targetLufs = ref(-14.0);
const bitDepth = ref(24);
const noLimiter = ref(false);
const result = ref(null);

const lmstudioModels = ref([]);
const lmstudioOnline = ref(null);

watch(
  () => props.config,
  (cfg) => {
    if (cfg?.ai?.default_provider) {
      selectedProvider.value = cfg.ai.default_provider;
    }
  },
  { immediate: true }
);

watch(selectedProvider, async (provider) => {
  if (provider === "lmstudio") {
    await loadLmStudioModels();
  }
});

async function loadLmStudioModels() {
  try {
    const endpoint = props.config?.ai?.lmstudio?.endpoint || null;
    const status = await invoke("lmstudio_status", { endpoint });
    lmstudioOnline.value = status.running;
    lmstudioModels.value = status.running ? await invoke("lmstudio_models", { endpoint }) : [];
  } catch (_) {
    lmstudioOnline.value = false;
    lmstudioModels.value = [];
  }
}

function basename(path) {
  return path.split(/[\\/]/).pop();
}

async function addStems() {
  try {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const paths = await open({
      multiple: true,
      filters: [{ name: "Audio", extensions: ["wav", "flac", "aiff"] }],
    });
    if (!paths) return;
    const list = Array.isArray(paths) ? paths : [paths];
    const existing = new Set(stems.value.map((s) => s.path));
    for (const path of list) {
      if (!existing.has(path)) {
        stems.value.push({ path, name: basename(path) });
        existing.add(path);
      }
    }
  } catch (e) {
    showToast(`Import failed: ${e}`, "error");
  }
}

function removeStem(path) {
  stems.value = stems.value.filter((s) => s.path !== path);
}

function handleClose() {
  if (state.processing) return;
  emit("close");
}

async function handleMasterStems() {
  if (stems.value.length === 0) return;

  result.value = null;
  state.processing = true;
  state.processingMessage = applyAiEq.value
    ? "Applying per-stem AI EQ, then summing and mastering..."
    : "Summing and mastering stems...";
  state.processingProgress = 0;

  try {
    const request = {
      stem_paths: stems.value.map((s) => s.path),
      output_path: null,
      apply_ai_eq: applyAiEq.value,
      backend: selectedBackend.value,
      ai_provider: selectedBackend.value === "ai" ? selectedProvider.value : null,
      lmstudio_model:
        selectedBackend.value === "ai" && selectedProvider.value === "lmstudio"
          ? selectedLmStudioModel.value || null
          : null,
      bit_depth: bitDepth.value,
      target_lufs: targetLufs.value,
      preset: selectedPreset.value || null,
      no_limiter: noLimiter.value,
    };

    result.value = await invoke("master_stems", { request });
    showToast("Stem mastering complete!", "success");
  } catch (e) {
    showToast(`Stem mastering failed: ${e}`, "error");
  } finally {
    state.processing = false;
  }
}
</script>

<template>
  <Transition name="scale">
    <div v-if="visible" class="dialog-overlay" @click.self="handleClose">
      <div class="dialog" style="width: 580px;">
        <div class="dialog-header">
          <h2 class="dialog-title gradient-text">Stem Master</h2>
          <button class="close-btn" @click="handleClose">&times;</button>
        </div>

        <div class="dialog-body">
          <p class="intro-text">
            Import the individual stems you exported from your DAW. Each one can get a light,
            level-preserving AI EQ pass, then they're summed at unity gain and run through the
            full mastering chain once — so your mix balance is never touched by loudness or
            dynamics processing.
          </p>

          <!-- Stem list -->
          <div class="form-group">
            <div class="stem-list-header">
              <label class="form-label">Stems ({{ stems.length }})</label>
              <button class="btn btn-ghost btn-sm" @click="addStems">+ Add Stems</button>
            </div>
            <div v-if="stems.length === 0" class="stem-empty">
              No stems added yet. Export each track from your DAW as a separate WAV and add them here.
            </div>
            <div v-else class="stem-list">
              <div v-for="s in stems" :key="s.path" class="stem-row">
                <span class="stem-name">{{ s.name }}</span>
                <button class="stem-remove" @click="removeStem(s.path)" title="Remove">&times;</button>
              </div>
            </div>
          </div>

          <!-- AI EQ toggle -->
          <div class="form-group">
            <label class="toggle-label">
              <input type="checkbox" v-model="applyAiEq" />
              <span class="toggle-text">Apply light AI EQ to each stem before summing (no level changes)</span>
            </label>
          </div>

          <!-- Preset -->
          <div class="form-group">
            <label class="form-label">Preset (final master)</label>
            <div class="preset-grid">
              <button
                v-for="preset in presets"
                :key="preset.name"
                class="preset-card"
                :class="{ active: selectedPreset === preset.name }"
                @click="selectedPreset = preset.name; targetLufs = preset.target_lufs"
              >
                <span class="preset-name">{{ preset.name }}</span>
                <span class="preset-lufs">{{ preset.target_lufs }} LUFS</span>
                <span class="preset-desc">{{ preset.description }}</span>
              </button>
            </div>
          </div>

          <!-- Backend -->
          <div class="form-group">
            <label class="form-label">Backend (final master)</label>
            <div class="backend-grid">
              <button
                class="backend-card"
                :class="{ active: selectedBackend === 'auto' }"
                @click="selectedBackend = 'auto'"
              >
                <span class="backend-name">Auto</span>
                <span class="backend-desc">Best available</span>
              </button>
              <button
                v-for="b in backends"
                :key="b.name"
                class="backend-card"
                :class="{
                  active: selectedBackend === b.name.toLowerCase(),
                  unavailable: !b.available,
                }"
                @click="b.available ? (selectedBackend = b.name.toLowerCase()) : null"
              >
                <span class="backend-name">{{ b.name }}</span>
                <span class="backend-status" :class="{ ok: b.available }">
                  {{ b.available ? 'Ready' : 'N/A' }}
                </span>
              </button>
            </div>
          </div>

          <!-- AI Provider -->
          <Transition name="slide-up">
            <div v-if="selectedBackend === 'ai'" class="form-group">
              <label class="form-label">AI Provider</label>
              <select v-model="selectedProvider" class="form-input">
                <option value="ollama">Ollama (Local)</option>
                <option value="lmstudio">LM Studio (Local)</option>
                <option value="keyhanstudio">KeyhanStudio API</option>
                <option value="openai">OpenAI</option>
                <option value="anthropic">Anthropic</option>
              </select>
            </div>
          </Transition>

          <!-- LM Studio model -->
          <Transition name="slide-up">
            <div v-if="selectedBackend === 'ai' && selectedProvider === 'lmstudio'" class="form-group">
              <label class="form-label">LM Studio Model</label>
              <div class="lmstudio-row">
                <select v-model="selectedLmStudioModel" class="form-input">
                  <option value="">-- Select Model --</option>
                  <option v-for="m in lmstudioModels" :key="m.id" :value="m.id">{{ m.id }}</option>
                </select>
                <span class="lmstudio-status" :class="lmstudioOnline ? 'status-ok' : 'status-err'">
                  {{ lmstudioOnline ? 'Online' : 'Offline' }}
                </span>
                <button class="btn btn-ghost btn-sm" @click="loadLmStudioModels">Refresh</button>
              </div>
            </div>
          </Transition>

          <!-- Settings row -->
          <div class="form-row">
            <div class="form-group" style="flex: 1;">
              <label class="form-label">Target LUFS</label>
              <input type="number" class="form-input" v-model.number="targetLufs" min="-30" max="-5" step="0.5" />
            </div>
            <div class="form-group" style="flex: 1;">
              <label class="form-label">Bit Depth</label>
              <select v-model.number="bitDepth" class="form-input">
                <option :value="16">16-bit</option>
                <option :value="24">24-bit</option>
                <option :value="32">32-bit float</option>
              </select>
            </div>
          </div>

          <div class="form-group">
            <label class="toggle-label">
              <input type="checkbox" v-model="noLimiter" />
              <span class="toggle-text">Disable limiter</span>
            </label>
          </div>

          <!-- Result -->
          <div v-if="result" class="result-box">
            <div class="result-title">Done</div>
            <div class="result-row">Output: <span class="mono">{{ result.output_path }}</span></div>
            <div v-if="result.post_analysis" class="result-row">
              LUFS: {{ result.post_analysis.lufs_integrated.toFixed(1) }} ·
              True Peak: {{ result.post_analysis.true_peak_db.toFixed(1) }} dBTP
            </div>
          </div>
        </div>

        <div class="dialog-footer">
          <button class="btn btn-ghost" @click="handleClose" :disabled="state.processing">Cancel</button>
          <button
            class="btn btn-primary"
            @click="handleMasterStems"
            :disabled="stems.length === 0 || state.processing"
          >
            Master Stems
          </button>
        </div>
      </div>
    </div>
  </Transition>
</template>

<style scoped>
.dialog-body { display: flex; flex-direction: column; gap: 4px; }

.intro-text {
  font-size: 12px;
  color: var(--text-dim);
  line-height: 1.5;
  margin-bottom: 8px;
}

.stem-list-header { display: flex; align-items: center; justify-content: space-between; }

.stem-empty {
  padding: 16px;
  border: 1px dashed var(--border-light);
  border-radius: 10px;
  text-align: center;
  font-size: 12px;
  color: var(--text-muted);
}

.stem-list { display: flex; flex-direction: column; gap: 4px; max-height: 160px; overflow-y: auto; }

.stem-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 6px 10px;
  border-radius: 8px;
  background: var(--bg-input);
  border: 1px solid var(--border-light);
}

.stem-name { font-size: 12px; color: var(--text); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

.stem-remove {
  border: none;
  background: transparent;
  color: var(--text-muted);
  cursor: pointer;
  font-size: 16px;
  line-height: 1;
  padding: 0 4px;
}
.stem-remove:hover { color: var(--danger); }

.preset-grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }

.preset-card {
  padding: 10px; border-radius: 10px; border: 1px solid var(--border-light);
  background: var(--bg-input); cursor: pointer; text-align: center;
  display: flex; flex-direction: column; gap: 4px; transition: all 0.2s ease;
}
.preset-card:hover { border-color: var(--cyan); }
.preset-card.active { border-color: var(--cyan); background-color: var(--cyan-subtle); }
.preset-name { font-size: 12px; font-weight: 700; color: var(--text-bright); text-transform: capitalize; }
.preset-lufs { font-size: 13px; font-weight: 700; font-family: var(--font-mono); color: var(--cyan); }
.preset-desc { font-size: 10px; color: var(--text-muted); }

.backend-grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }

.backend-card {
  padding: 10px; border-radius: 10px; border: 1px solid var(--border-light);
  background: var(--bg-input); cursor: pointer; text-align: center;
  display: flex; flex-direction: column; gap: 4px; transition: all 0.2s ease;
}
.backend-card:hover:not(.unavailable) { border-color: var(--cyan); }
.backend-card.active { border-color: var(--cyan); background-color: var(--cyan-subtle); }
.backend-card.unavailable { opacity: 0.5; cursor: not-allowed; }
.backend-name { font-size: 12px; font-weight: 700; color: var(--text-bright); }
.backend-status { font-size: 10px; font-weight: 600; color: var(--danger); }
.backend-status.ok { color: var(--success); }
.backend-desc { font-size: 10px; color: var(--text-muted); }

.form-row { display: flex; gap: 12px; }

.toggle-label { display: flex; align-items: center; gap: 8px; cursor: pointer; }
.toggle-label input { accent-color: var(--cyan); }
.toggle-text { font-size: 12px; color: var(--text); }

.lmstudio-row { display: flex; gap: 8px; align-items: center; }
.lmstudio-row .form-input { flex: 1; }

.lmstudio-status {
  font-size: 10px;
  font-weight: 700;
  padding: 3px 10px;
  border-radius: 20px;
  white-space: nowrap;
}

.status-ok { background: rgba(34, 197, 94, 0.15); color: var(--success); }
.status-err { background: rgba(239, 68, 68, 0.15); color: var(--danger); }

.result-box {
  margin-top: 8px;
  padding: 12px;
  border-radius: 10px;
  background: rgba(34, 197, 94, 0.08);
  border: 1px solid rgba(34, 197, 94, 0.25);
}
.result-title { font-size: 12px; font-weight: 700; color: var(--success); margin-bottom: 4px; }
.result-row { font-size: 11px; color: var(--text-dim); }
.mono { font-family: var(--font-mono); }
</style>
