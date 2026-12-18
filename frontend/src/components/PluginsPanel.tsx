import React, { useCallback, useEffect, useState } from 'react';
import {
  discoverPlugins,
  disablePlugin,
  enablePlugin,
  fetchNodeDefinitions,
  isTauriRuntime,
  type PluginView,
} from '../bridge';
import { setDynamicDefinitions } from '../nodeLibrary';
import { Badge, Button, EmptyState } from '../ui';

interface PluginsPanelProps {
  /** Called after the node catalog changed so the editor can refresh. */
  onCatalogChanged: () => void;
}

export function PluginsPanel({ onCatalogChanged }: PluginsPanelProps) {
  const tauri = isTauriRuntime();
  const [plugins, setPlugins] = useState<PluginView[]>([]);
  const [problems, setProblems] = useState<string[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const refreshCatalog = useCallback(async () => {
    const definitions = await fetchNodeDefinitions();
    if (definitions) setDynamicDefinitions(definitions);
    onCatalogChanged();
  }, [onCatalogChanged]);

  const scan = useCallback(async () => {
    if (!tauri) {
      setNotice(
        'Plugin yönetimi yalnızca FlowForge masaüstü çalışma zamanında kullanılabilir; tarayıcı önizlemesinde yerleşik katalog kullanılır.',
      );
      return;
    }
    setBusy('discover');
    try {
      const result = await discoverPlugins();
      if (result) {
        setPlugins(result.plugins);
        setProblems(result.problems);
        setNotice(null);
      }
    } catch (error) {
      setNotice(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(null);
    }
  }, [tauri]);

  useEffect(() => {
    void scan();
  }, [scan]);

  const toggle = async (plugin: PluginView) => {
    setBusy(plugin.id);
    try {
      if (plugin.enabled) {
        await disablePlugin(plugin.id);
      } else {
        await enablePlugin(plugin.id);
      }
      await refreshCatalog();
      const result = await discoverPlugins();
      if (result) {
        setPlugins(result.plugins);
        setProblems(result.problems);
      }
      setNotice(null);
    } catch (error) {
      setNotice(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="panel settings-panel">
      <div className="panel-header">
        <div>
          <h3>Plugins</h3>
          <p className="muted">Keşfedilen plugin paketlerini etkinleştirin veya devre dışı bırakın.</p>
        </div>
        <Button size="sm" variant="ghost" onClick={scan} disabled={!tauri || busy === 'discover'}>
          Tara
        </Button>
      </div>

      {notice && <div className="callout">{notice}</div>}
      {problems.length > 0 && <div className="callout error">{problems.join(' · ')}</div>}

      {!plugins.length ? (
        <EmptyState
          title="Plugin bulunamadı"
          description={
            tauri
              ? 'plugins/ dizinine bir plugin.json manifesti ekleyip yeniden tarayın.'
              : 'Masaüstü çalışma zamanında plugins/ dizini taranır.'
          }
        />
      ) : (
        <div className="plugin-list">
          {plugins.map((plugin) => (
            <div key={plugin.id} className="plugin-row">
              <div className="plugin-info">
                <div className="plugin-title">
                  <strong>{plugin.name}</strong>
                  <code>
                    {plugin.id}@{plugin.version}
                  </code>
                  <Badge tone={plugin.compatible ? 'success' : 'danger'}>
                    {plugin.compatible ? `API v${plugin.apiVersion}` : 'uyumsuz'}
                  </Badge>
                  <Badge tone={plugin.enabled ? 'success' : 'neutral'}>
                    {plugin.enabled ? 'etkin' : 'devre dışı'}
                  </Badge>
                </div>
                {plugin.description && <p>{plugin.description}</p>}
                <div className="plugin-nodes">
                  {plugin.nodes.map((node) => (
                    <span key={node.typeId} className="plugin-node-chip">
                      {node.name} <code>{node.typeId}</code>
                    </span>
                  ))}
                </div>
              </div>
              <Button
                size="sm"
                variant={plugin.enabled ? 'danger' : 'primary'}
                disabled={!plugin.compatible || busy === plugin.id || !tauri}
                onClick={() => toggle(plugin)}
              >
                {plugin.enabled ? 'Devre dışı bırak' : 'Etkinleştir'}
              </Button>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
