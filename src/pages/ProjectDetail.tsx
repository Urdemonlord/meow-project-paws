import { useCallback, useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { DashboardLayout } from "@/components/layout/DashboardLayout";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import { ArrowLeft, Calendar, User } from "lucide-react";
import ProjectChat from "@/components/project/ProjectChat";
import TeamManagement from "@/components/project/TeamManagement";
import ProjectTimeline from "@/components/project/ProjectTimeline";
import ProjectNotes from "@/components/project/ProjectNotes";
import ProjectAssets from "@/components/project/ProjectAssets";
import ProjectTaskAssignments from "@/components/project/ProjectTaskAssignments";
import { getErrorMessage } from "@/lib/utils";
import ProjectKanbanBoard from "@/components/project/ProjectKanbanBoard";

interface Project {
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

interface Task {
  id: string;
  title: string;
  status: string;
  priority: string;
  description?: string | null;
  deadline: string | null;
  assigned_to: string | null;
  profiles?: {
    id: string;
    full_name: string | null;
    username: string | null;
    avatar_url: string | null;
  } | null;
}

const ProjectDetail = () => {
  const { id } = useParams();
  const navigate = useNavigate();
  const { toast } = useToast();
  const [project, setProject] = useState<Project | null>(null);
  const [tasks, setTasks] = useState<Task[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [currentUserId, setCurrentUserId] = useState<string | null>(null);
  const getCurrentUser = useCallback(async () => {
    const { data: { user } } = await supabase.auth.getUser();
    setCurrentUserId(user?.id || null);
  }, []);

  const fetchProjectDetails = useCallback(async () => {
    try {
      const { data, error } = await supabase
        .from("projects")
        .select("*")
        .eq("id", id)
        .maybeSingle();

      if (error) throw error;
      if (!data) throw new Error("Project not found");
      setProject(data);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
      navigate("/projects");
    } finally {
      setIsLoading(false);
    }
  }, [id, navigate, toast]);

  const fetchProjectTasks = useCallback(async () => {
    try {
      const { data, error } = await supabase
        .from("tasks")
        .select(`
          id, 
          title,
          status,
          priority,
          description,
          deadline,
          assigned_to
        `)
        .eq("project_id", id)
        .order("created_at", { ascending: false });

      if (error) throw error;
      
      // Fetch profiles for assigned users
      const tasksWithProfiles = await Promise.all(
        (data || []).map(async (task) => {
          if (task.assigned_to) {
            const { data: profile } = await supabase
              .from("profiles")
              .select("id, full_name, username, avatar_url")
              .eq("id", task.assigned_to)
              .single();
            
            return { ...task, profiles: profile };
          }
          return { ...task, profiles: null };
        })
      );
      
      setTasks(tasksWithProfiles);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    }
  }, [id, toast]);

  useEffect(() => {
    if (id) {
      void fetchProjectDetails();
      void fetchProjectTasks();
      void getCurrentUser();
    }
  }, [fetchProjectDetails, fetchProjectTasks, getCurrentUser, id]);

  if (isLoading) {
    return (
      <DashboardLayout>
        <div className="flex items-center justify-center py-12">
          <div className="animate-spin rounded-full h-12 w-12 border-b-2 border-primary"></div>
        </div>
      </DashboardLayout>
    );
  }

  if (!project) return null;

  return (
    <DashboardLayout>
      <div className="space-y-4 md:space-y-6">
        <div className="flex items-center gap-2 md:gap-4">
          <Button variant="ghost" size="icon" onClick={() => navigate("/projects")} className="flex-shrink-0">
            <ArrowLeft className="h-5 w-5" />
          </Button>
          <div className="flex-1 min-w-0">
            <h1 className="text-xl md:text-3xl font-bold glow-text truncate">{project.name}</h1>
            <p className="text-xs md:text-sm text-muted-foreground hidden sm:block">Project details and tasks</p>
          </div>
          <Badge variant={project.status === "active" ? "default" : "secondary"} className="flex-shrink-0">
            {project.status}
          </Badge>
        </div>

        <div className="grid gap-4 md:gap-6 md:grid-cols-2">
          <Card className="glass">
            <CardHeader className="pb-3 md:pb-6">
              <CardTitle className="text-base md:text-lg">Project Information</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3 md:space-y-4 text-sm md:text-base">
              {project.description && (
                <div>
                  <p className="text-xs md:text-sm text-muted-foreground mb-1">Description</p>
                  <p className="text-sm md:text-base">{project.description}</p>
                </div>
              )}
              {project.client_name && (
                <div className="flex items-center gap-2">
                  <User className="h-3 w-3 md:h-4 md:w-4 text-muted-foreground flex-shrink-0" />
                  <span className="text-xs md:text-sm text-muted-foreground">Client:</span>
                  <span className="text-sm md:text-base truncate">{project.client_name}</span>
                </div>
              )}
              {project.deadline && (
                <div className="flex items-center gap-2">
                  <Calendar className="h-3 w-3 md:h-4 md:w-4 text-muted-foreground flex-shrink-0" />
                  <span className="text-xs md:text-sm text-muted-foreground">Deadline:</span>
                  <span className="text-sm md:text-base">{new Date(project.deadline).toLocaleDateString()}</span>
                </div>
              )}
              <div className="text-sm md:text-base">
                <span className="text-xs md:text-sm text-muted-foreground">Created:</span>{" "}
                {new Date(project.created_at).toLocaleDateString()}
              </div>
            </CardContent>
          </Card>

          <div className="space-y-3 md:space-y-4">
            {tasks.length > 0 && (
              <div className="flex justify-end">
                <Button
                  variant="outline"
                  size="sm"
                  className="text-xs md:text-sm h-8 md:h-9"
                  onClick={() =>
                    document
                      .getElementById("task-assignments")
                      ?.scrollIntoView({ behavior: "smooth", block: "start" })
                  }
                >
                  <span className="hidden sm:inline">Kelola Penugasan</span>
                  <span className="sm:hidden">Assign</span>
                </Button>
              </div>
            )}
            <ProjectKanbanBoard
              projectId={id!}
              tasks={tasks}
              onTasksChange={fetchProjectTasks}
            />
          </div>
        </div>

        <div className="grid gap-4 md:gap-6 lg:grid-cols-2 mt-4 md:mt-6">
          <TeamManagement
            projectId={id!}
            isCreator={project.created_by === currentUserId}
          />
          <ProjectTimeline
            projectId={id!}
            startDate={project.start_date}
            deadline={project.deadline}
            isCreator={project.created_by === currentUserId}
            onUpdate={fetchProjectDetails}
          />
        </div>
        <div className="mt-4 md:mt-6" id="task-assignments">
          <ProjectTaskAssignments
            projectId={id!}
            onAssignmentsChange={fetchProjectTasks}
          />
        </div>

        <div className="grid gap-4 md:gap-6 lg:grid-cols-2 mt-4 md:mt-6">
          <ProjectNotes projectId={id!} />
          <ProjectAssets projectId={id!} />
        </div>

        <div className="mt-4 md:mt-6">
          <ProjectChat projectId={id!} />
        </div>
      </div>
    </DashboardLayout>
  );
};

export default ProjectDetail;
