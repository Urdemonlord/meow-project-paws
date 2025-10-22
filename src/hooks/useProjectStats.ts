import { useQuery } from "@tanstack/react-query";
import { supabase } from "@/integrations/supabase/client";

export interface ProjectStats {
  totalProjects: number;
  completedTasks: number;
  pendingTasks: number;
  teamMembers: number;
}

const placeholderStats: ProjectStats = {
  totalProjects: 0,
  completedTasks: 0,
  pendingTasks: 0,
  teamMembers: 0,
};

const fetchProjectStats = async (): Promise<ProjectStats> => {
  const {
    data: { user },
  } = await supabase.auth.getUser();

  if (!user) {
    return placeholderStats;
  }

  const { count: projectsCount, error: projectsError } = await supabase
    .from("projects")
    .select("*", { count: "exact", head: true });

  if (projectsError) throw projectsError;

  const { data: tasks, error: tasksError } = await supabase
    .from("tasks")
    .select("status");

  if (tasksError) throw tasksError;

  const { data: members, error: membersError } = await supabase
    .from("project_members")
    .select("user_id");

  if (membersError) throw membersError;

  const completedCount = tasks?.filter((task) => task.status === "done").length || 0;
  const pendingCount = tasks?.filter((task) => task.status === "todo").length || 0;
  const uniqueMembers = new Set(members?.map((member) => member.user_id) || []);

  return {
    totalProjects: projectsCount || 0,
    completedTasks: completedCount,
    pendingTasks: pendingCount,
    teamMembers: uniqueMembers.size,
  };
};

export const useProjectStats = () =>
  useQuery<ProjectStats>({
    queryKey: ["projects", "stats"],
    queryFn: fetchProjectStats,
    placeholderData: placeholderStats,
    staleTime: 1000 * 60,
  });
