import React, { useCallback, useMemo } from 'react';
import { FlatList, View, Text, Pressable, StyleSheet, Platform } from 'react-native';
import { Ionicons } from '@expo/vector-icons';
import { colors, spacing, typography, themedStyleSheet } from '../theme';
import { chevronRotate } from '../utils/sections';
import TaskRow from './TaskRow';

// A virtualized list of titled sections whose header STAYS PINNED to the top
// while you scroll through that section's tasks, then is pushed up by the next
// section's header (iOS-style sticky headers) — so you always know which group
// the rows on screen belong to. Used for the plain, non-drag multi-section
// lists: an Area's Today / Upcoming / Overdue roll-up and the Logbook's
// by-month groups (also Overdue / Trash).
//
// It uses the same technique as the calendar views (DayPlanner/WeekView/
// MonthCalendar): a single FlatList over a flattened [title, header, ...tasks,
// header, ...tasks] array with `stickyHeaderIndices` on the header rows. That
// works identically on web and native (unlike CSS `position: sticky`, which
// react-native-web only honours outside a virtualized cell) and stays windowed,
// so even a thousands-row Logbook is cheap. The page title rides as the first
// (non-sticky) row instead of ListHeaderComponent, so the sticky indices are
// plain data indices with no header-offset ambiguity.
export default function StickyTaskSections({
  sections,
  header,
  showProject = false,
  onOpenTask,
  onToggleSection,
  onToggleMore,
  // Left inset applied to headers/rows (not the title) so these non-drag lists
  // line up with the project drag list's handle-gutter on wide layouts.
  inset = 0,
  contentPadding,
}) {
  const { data, stickyIndices } = useMemo(() => {
    const rows = [];
    const sticky = [];
    if (header) rows.push({ type: 'title', key: '__title__' });
    sections.forEach((section) => {
      if (section.title) {
        sticky.push(rows.length);
        rows.push({ type: 'header', key: `h:${section.key}`, section });
      }
      const sp = section.showProject ?? showProject;
      section.data.forEach((task) => rows.push({ type: 'task', key: task.id, task, showProject: sp }));
      if (section.more) {
        rows.push({ type: 'more', key: `more:${section.sectionKey}`, section });
      }
    });
    return { data: rows, stickyIndices: sticky };
  }, [sections, showProject, header]);

  const renderItem = useCallback(
    ({ item }) => {
      if (item.type === 'title') return header || null;
      if (item.type === 'header') {
        const s = item.section;
        const canToggle = onToggleSection && s.sectionKey != null;
        const inner = (
          <View style={[styles.header, inset ? { paddingLeft: spacing.lg + inset } : null]}>
            {canToggle && (
              <Ionicons
                name="chevron-forward"
                size={16}
                color={colors.textSecondary}
                style={{ marginRight: 4, transform: [{ rotate: chevronRotate(s.chevron ?? (s.collapsed ? 'collapsed' : 'full')) }] }}
              />
            )}
            {s.icon && (
              <Ionicons
                name={s.icon}
                size={s.iconColor ? 16 : 14}
                color={s.iconColor || colors.textTertiary}
                style={{ marginRight: 6 }}
              />
            )}
            <Text
              style={[styles.title, s.iconColor && { color: s.iconColor }]}
              numberOfLines={1}
            >
              {s.title}
            </Text>
            {s.subtitle ? (
              <Text style={styles.subtitle} numberOfLines={1}>
                {s.subtitle}
              </Text>
            ) : null}
          </View>
        );
        return canToggle ? (
          <Pressable onPress={() => onToggleSection(s.sectionKey)}>{inner}</Pressable>
        ) : (
          inner
        );
      }
      if (item.type === 'more') {
        const s = item.section;
        const tint = s.iconColor || colors.accent;
        return (
          <Pressable
            style={[styles.more, inset ? { paddingLeft: spacing.lg + inset } : null]}
            onPress={() => onToggleMore && onToggleMore(s.sectionKey, s.more.action)}
          >
            <View style={styles.moreCheckCol}>
              <Ionicons name={s.more.action === 'more' ? 'chevron-down' : 'chevron-up'} size={15} color={tint} />
            </View>
            <Text style={[styles.moreText, { color: tint }]}>
              {s.more.action === 'more' ? `Show ${s.more.hidden} more` : 'Show less'}
            </Text>
          </Pressable>
        );
      }
      return (
        <View style={inset ? { paddingLeft: inset } : null}>
          <TaskRow
            task={item.task}
            showProject={item.showProject}
            onPress={() => onOpenTask(item.task.id)}
          />
        </View>
      );
    },
    [header, onOpenTask, onToggleSection, onToggleMore, inset]
  );

  return (
    <FlatList
      style={styles.list}
      data={data}
      keyExtractor={(it) => it.key}
      renderItem={renderItem}
      stickyHeaderIndices={stickyIndices}
      keyboardShouldPersistTaps="handled"
      // Windowing keeps the DOM small so a long Logbook stays smooth.
      initialNumToRender={24}
      maxToRenderPerBatch={24}
      windowSize={11}
      removeClippedSubviews={Platform.OS !== 'web'}
      contentContainerStyle={contentPadding}
    />
  );
}

const styles = themedStyleSheet(() => ({
  list: { flex: 1 },
  header: {
    flexDirection: 'row',
    alignItems: 'baseline',
    paddingHorizontal: spacing.lg,
    paddingTop: spacing.md,
    paddingBottom: spacing.xs,
    // Gap between sections. Margin (not padding) keeps the pinned header compact
    // while separating a section from the one above it in the scroll.
    marginTop: spacing.lg,
    // Opaque so tasks scroll *under* the pinned header, not through it.
    backgroundColor: colors.background,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: colors.separator,
  },
  title: { ...typography.heading, color: colors.text },
  subtitle: { ...typography.subhead, color: colors.textTertiary, marginLeft: spacing.sm },
  more: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: spacing.md,
    paddingHorizontal: spacing.lg,
    paddingVertical: spacing.sm,
    ...(Platform.OS === 'web' ? { cursor: 'pointer' } : null),
  },
  moreCheckCol: { width: 22, alignItems: 'center' },
  moreText: { ...typography.subhead, fontWeight: '600' },
}));
