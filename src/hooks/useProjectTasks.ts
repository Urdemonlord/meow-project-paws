import { useQuery } from "@tanstack/react-query";
import { supabase } from "@/integrations/supabase/client";

export interface ProjectTask {
  id: string;
  title: string;
  status: string;
  priority: string;
  description?: string | null;
  deadline: string | null;
  assigned_to: string | null;
  project_id?: string;
  created_by?: string;
  profiles?: {
    id: string;
    full_name: string | null;
    username: string | null;
    avatar_url: string | null;
  } | null;
}

export interface UseProjectTasksOptions {
  projectId?: string | null;
  assignedToCurrentUser?: boolean;
  includeProfiles?: boolean;
  limit?: number;
  excludeStatuses?: string[];
  orderBy?: {
    column: string;
    ascending?: boolean;
    nullsFirst?: boolean;
  };
  enabled?: boolean;
}

const fetchProjectTasks = async (options: UseProjectTasksOptions = {}): Promise<ProjectTask[]> => {
  const {
    projectId,
    assignedToCurrentUser,
    includeProfiles,
    limit,
    excludeStatuses,
    orderBy,
  } = options;

  let currentUserId: string | null = null;

  if (assignedToCurrentUser) {
    const {
      data: { user },
    } = await supabase.auth.getUser();

    if (!user) {
      return [];
    }

    currentUserId = user.id;
  }

  let query = supabase
    .from("tasks")
    .select(
      `id, title, status, priority, description, deadline, assigned_to, project_id, created_by`
    );

  if (projectId) {
    query = query.eq("project_id", projectId);
  }

  if (assignedToCurrentUser && currentUserId) {
    query = query.or(`assigned_to.eq.${currentUserId},created_by.eq.${currentUserId}`);
  }

  if (excludeStatuses && excludeStatuses.length > 0) {
    const formatted = excludeStatuses
      .map((status) => `"${status}"`)
      .join(",");
    query = query.not("status", "in", `(${formatted})`);
  }

  if (orderBy) {
    query = query.order(orderBy.column, {
      ascending: orderBy.ascending ?? true,
      nullsFirst: orderBy.nullsFirst,
    });
  }

  if (typeof limit === "number") {
    query = query.limit(limit);
  }

  const { data, error } = await query;

  if (error) throw error;

  let tasks = data || [];

  if (includeProfiles && tasks.length > 0) {
    const assignedIds = Array.from(
      new Set(tasks.map((task) => task.assigned_to).filter((id): id is string => Boolean(id)))
    );

    if (assignedIds.length > 0) {
      const { data: profiles, error: profileError } = await supabase
        .from("profiles")
        .select("id, full_name, username, avatar_url")
        .in("id", assignedIds);

      if (profileError) throw profileError;

      const profileMap = new Map((profiles || []).map((profile) => [profile.id, profile]));
      tasks = tasks.map((task) => ({
        ...task,
        profiles: task.assigned_to ? profileMap.get(task.assigned_to) || null : null,
      }));
    } else {
      tasks = tasks.map((task) => ({ ...task, profiles: null }));
    }
  }

  return tasks;
};

export const useProjectTasks = (options: UseProjectTasksOptions = {}) => {
  const queryKey = [
    "tasks",
    {
      projectId: options.projectId ?? null,
      assignedToCurrentUser: options.assignedToCurrentUser ?? false,
      limit: options.limit ?? null,
      excludeStatuses: options.excludeStatuses ?? null,
      includeProfiles: options.includeProfiles ?? false,
      orderBy: options.orderBy
        ? `${options.orderBy.column}:${options.orderBy.ascending === false ? "desc" : "asc"}:${options.orderBy.nullsFirst ? "nf" : "nl"}`
        : null,
    },
  ] as const;

  return useQuery<ProjectTask[]>({
    queryKey,
    queryFn: () => fetchProjectTasks(options),
    placeholderData: [],
    enabled: options.enabled ?? true,
    staleTime: 1000 * 30,
  });
};
