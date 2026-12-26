import React from 'react';
import { View, Text, Pressable, StyleSheet, ScrollView } from 'react-native';
import { Ionicons } from '@expo/vector-icons';
import BottomSheet from './BottomSheet';
import { colors, spacing, typography, themedStyleSheet } from '../theme';
import { useTasks } from '../store/TasksContext';

// "Move to" picker — assign a task to Inbox or a Project. Areas can't hold tasks
// of their own, so they appear only as (non-selectable) headers grouping their
// projects.
export default function MoveSheet({ visible, onClose, task, onMove }) {
  const { state } = useTasks();

  const choose = (patch) => {
    onMove(patch);
    onClose();
  };

  const currentProject = task?.projectId;

  const Row = ({ icon, glyph, color, label, active, onPress, indent }) => (
    <Pressable
      style={[styles.row, indent && { paddingLeft: spacing.xl + spacing.md }]}
      onPress={onPress}
    >
      {glyph || <Ionicons name={icon} size={18} color={color} style={styles.icon} />}
      <Text style={styles.label} numberOfLines={1}>
        {label}
      </Text>
      {active && <Ionicons name="checkmark" size={20} color={colors.accent} />}
    </Pressable>
  );

  // A project's leading glyph: its emoji if set, otherwise a "#" tinted in its color
  // (matches how projects render in the sidebar).
  const projectGlyph = (p) =>
    p.emoji ? (
      <Text style={styles.glyphEmoji}>{p.emoji}</Text>
    ) : (
      <Text style={[styles.glyphHash, { color: p.color }]}>#</Text>
    );

  return (
    <BottomSheet visible={visible} onClose={onClose} title="Move To">
      <ScrollView style={{ maxHeight: 420 }}>
        <Row
          icon="file-tray-outline"
          color={colors.accent}
          label="Inbox"
          active={!task?.projectId && !task?.areaId}
          onPress={() => choose({ projectId: null, areaId: null, headingId: null })}
        />

        {state.areas.map((area) => {
          const projects = state.projects.filter((p) => p.areaId === area.id);
          return (
            <View key={area.id}>
              <View style={styles.areaHeader}>
                <Ionicons name="cube-outline" size={15} color={area.color} style={styles.icon} />
                <Text style={styles.areaHeaderText} numberOfLines={1}>{area.name}</Text>
              </View>
              {projects.map((p) => (
                <Row
                  key={p.id}
                  glyph={projectGlyph(p)}
                  label={p.name}
                  indent
                  active={currentProject === p.id}
                  onPress={() =>
                    choose({ projectId: p.id, areaId: p.areaId, headingId: null })
                  }
                />
              ))}
            </View>
          );
        })}

        {/* Projects with no area */}
        {state.projects
          .filter((p) => !p.areaId)
          .map((p) => (
            <Row
              key={p.id}
              glyph={projectGlyph(p)}
              label={p.name}
              active={currentProject === p.id}
              onPress={() => choose({ projectId: p.id, areaId: null, headingId: null })}
            />
          ))}
      </ScrollView>
    </BottomSheet>
  );
}

const styles = themedStyleSheet(() => ({
  row: {
    flexDirection: 'row',
    alignItems: 'center',
    paddingVertical: spacing.md,
    paddingHorizontal: spacing.sm,
    gap: spacing.md,
  },
  icon: { width: 22, textAlign: 'center' },
  glyphEmoji: { width: 22, textAlign: 'center', fontSize: 16 },
  glyphHash: { width: 22, textAlign: 'center', fontSize: 18, fontWeight: '700' },
  label: { flex: 1, ...typography.body, color: colors.text },
  areaHeader: {
    flexDirection: 'row', alignItems: 'center', gap: spacing.sm,
    paddingTop: spacing.md, paddingBottom: 4, paddingHorizontal: spacing.sm,
  },
  areaHeaderText: {
    flex: 1, ...typography.caption, color: colors.textTertiary,
    fontWeight: '700', textTransform: 'uppercase', letterSpacing: 0.5,
  },
}));
