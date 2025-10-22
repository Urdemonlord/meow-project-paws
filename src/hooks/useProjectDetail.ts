import { useQuery } from "@tanstack/react-query";
import { supabase } from "@/integrations/supabase/client";

export interface ProjectDetailData {
  id: string;
  name: string;
  description: string | null;
  status: string;
  deadline: string | null;
  start_date: string | null;
  client_name: string | null;
  created_at: string;
  created_by: string;
}

const fetchProjectDetail = async (projectId: string): Promise<ProjectDetailData> => {
  const { data, error } = await supabase
    .from("projects")
    .select("*")
    .eq("id", projectId)
    .maybeSingle();

  if (error) throw error;
  if (!data) throw new Error("Project not found");

  return data;
};

export const useProjectDetail = (projectId?: string | null) =>
  useQuery<ProjectDetailData>({
    queryKey: ["projects", projectId],
    queryFn: () => fetchProjectDetail(projectId!),
    enabled: Boolean(projectId),
    staleTime: 1000 * 60,
  });
